//! Render the window off screen to a PNG, without opening anything on the desktop.
//!
//!     cargo run -p kounter --features test-support --example screenshot -- \
//!         [--live] [--page <name>] [--size WxH] [--accent RRGGBB] <out.png>
//!
//! Use `--pin N` on Overview for a sample N ticks ago, or `--list` for an unselected table.
//! By default it draws made-up readings, so the picture is the same every time. `--live`
//! asks the running collector instead (and waits a few ticks, so the small graphs have
//! something in them). `--page` picks the page: overview (the default), processes, cpu,
//! memory, gpu, disks, network, sensors or settings; `--processes` and `--settings` are short
//! for two of them. On the Processes page the busiest process (or firefox, in the made-up
//! readings) is selected and expanded. `--size` sets the window's size in logical pixels
//! (1280x960 by default). `--accent` draws with another accent color, and `--threads N` makes
//! up a CPU with N threads.

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use kounter::client::{self, Data, Detail, Gpu, Processes, Series, Status, Summary, Want};
use kounter::ui::Page;
use kounter_proto::{
    DiskInfo, FilesystemInfo, InterfaceInfo, KounterProxy, ProcessInfo, SensorInfo, sort,
};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut live = false;
    let mut pin = None;
    let mut list = false;
    let mut page = Page::Overview;
    let mut accent = None;
    let mut window_size = (1280.0, 960.0);
    let mut thread_count = None;
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--live" => live = true,
            "--pin" => {
                pin = Some(
                    args.next()
                        .ok_or("--pin needs an offset")?
                        .parse::<usize>()?,
                )
            }
            "--list" => list = true,
            "--processes" => page = Page::Processes,
            "--settings" => page = Page::Settings,
            "--page" => {
                let name = args.next().ok_or("--page needs a name")?;
                page = page_named(&name).ok_or(format!("no page called {name:?}"))?;
            }
            "--size" => {
                let spec = args.next().ok_or("--size needs WxH")?;
                let (w, h) = spec.split_once('x').ok_or("--size needs WxH")?;
                window_size = (w.parse()?, h.parse()?);
            }
            "--threads" => {
                thread_count = Some(args.next().ok_or("--threads needs a count")?.parse()?);
            }
            "--accent" => {
                let hex = args.next().ok_or("--accent needs a color")?;
                accent = Some(u32::from_str_radix(hex.trim_start_matches('#'), 16)?);
            }
            path => out = Some(path.to_owned()),
        }
    }
    let out = out.ok_or(
        "usage: screenshot [--live] [--page <name>] [--size WxH] [--accent RRGGBB] <out.png>",
    )?;
    let processes = page == Page::Processes;
    let data = if live {
        live_data(page)?
    } else {
        sample_data(page, thread_count)
    };
    let select = if processes && !list {
        data.detail_pid
    } else {
        None
    };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(kounter::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        kounter::init(cx);
        if let Some(hex) = accent {
            kounter::theme::set_accent(hex, cx);
        }
    });
    let window = cx.open_window(size(px(window_size.0), px(window_size.1)), |window, cx| {
        let view = cx.new(|cx| {
            let mut view = kounter::ui::Kounter::with_data(Data::default(), window, cx);
            if !live {
                view.set_hostname("workstation");
            }
            view.go(page, window, cx);
            // After going there: a page clears the last page's process list.
            view.set_data(data, cx);
            if let Some(offset) = pin {
                view.pin_sample(offset);
            }
            if let Some(pid) = select {
                view.select(pid, true, cx);
            }
            view
        });
        kounter::root(view, window, cx)
    })?;
    cx.simulate_window_scale_factor_change(window.into(), 2.0);
    cx.run_until_parked();
    // Time the UI thread alone, excluding renderer initialization and PNG encoding.
    if kounter::timing().is_some() {
        cx.update_window(window.into(), |_, window, cx| {
            let mut draws = Vec::with_capacity(101);
            for _ in 0..101 {
                window.refresh();
                let start = std::time::Instant::now();
                window.draw(cx).clear(cx);
                draws.push(start.elapsed());
            }
            draws.sort_unstable();
            eprintln!("{page:?} median redraw: {:?}", draws[50]);
        })?;
    }
    let image = cx.capture_screenshot(window.into())?;
    image.save(&out)?;
    println!("wrote {out} ({}×{})", image.width(), image.height());
    Ok(())
}

fn page_named(name: &str) -> Option<Page> {
    Some(match name {
        "overview" => Page::Overview,
        "processes" => Page::Processes,
        "cpu" => Page::Cpu,
        "memory" => Page::Memory,
        "gpu" => Page::Gpu,
        "disks" => Page::Disks,
        "network" => Page::Network,
        "sensors" => Page::Sensors,
        "settings" => Page::Settings,
        _ => return None,
    })
}

fn live_data(page: Page) -> zbus::Result<Data> {
    let all = page == Page::Processes;
    zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let proxy = KounterProxy::new(&conn).await?;
        let want = Want {
            processes: match page {
                Page::Processes => Processes::All,
                Page::Memory => Processes::Top(8, sort::MEMORY),
                Page::Gpu => Processes::Top(8, sort::GPU),
                Page::Disks => Processes::Top(8, sort::DISK),
                _ => Processes::Top(8, sort::CPU),
            },
            thread_history: page == Page::Cpu,
            disks: page == Page::Disks,
            filesystems: page == Page::Disks,
            interfaces: page == Page::Network,
            sensors: page == Page::Sensors,
            ..Want::default()
        };
        // Ask on several ticks: the first request for processes only starts the collector's
        // scans, and the small graphs fill one tick at a time.
        let mut data = Data::default();
        data.apply(client::fetch(proxy.clone(), want.clone()).await?);
        let mut ticks = futures_util::StreamExt::boxed(proxy.receive_tick().await?);
        for _ in 0..8 {
            futures_util::StreamExt::next(&mut ticks).await;
            let want = Want {
                last_collector: data.last_collector(),
                last_seq: data.last_seq(),
                last_tick: data.last_tick(),
                thread_history_full: data.thread_history_full,
                ..want.clone()
            };
            data.apply(client::fetch(proxy.clone(), want).await?);
        }
        if all && let Some(pid) = data.processes.first().map(|p| p.pid) {
            // Two readings, a tick apart, so the CPU graph has something in it.
            client::detail(&proxy, pid).await?;
            futures_util::StreamExt::next(&mut ticks).await;
            futures_util::StreamExt::next(&mut ticks).await;
            let detail = client::detail(&proxy, pid).await?;
            data.set_detail(pid, detail);
        }
        Ok(data)
    })
}

/// Deterministic desktop workload with bursts and stretches of idle time.
fn sample_data(page: Page, thread_count: Option<usize>) -> Data {
    let wave = |n: usize, base: f32, amp: f32, seed: f32| -> Series {
        let mut state = (seed as u32).wrapping_add(1);
        (0..n)
            .map(|i| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = state as f32 / u32::MAX as f32 - 0.5;
                let t = (n - i - 1) as f32;
                let burst = |center: f32, width: f32| (1. - (t - center).abs() / width).max(0.);
                let activity = ((t * 0.38 + seed).sin() * 0.24
                    + noise * 0.54
                    + (t * 0.095 + seed).sin() * 0.18
                    + burst(17., 4.) * 0.65
                    + burst(41., 2.) * 0.8)
                    .clamp(-1., 1.);
                if i + 1 == n {
                    base
                } else {
                    (base + amp * activity).max(0.)
                }
            })
            .collect()
    };
    let threads: Vec<f64> = [
        64., 12., 48., 7., 31., 3., 82., 22., 9., 15., 5., 41., 27., 2., 58., 11., 6., 19., 36.,
        4., 72., 8., 14., 25.,
    ]
    .into_iter()
    .cycle()
    .take(thread_count.unwrap_or(24))
    .collect();
    let proc = |name: &str, pid, ppid, cpu, memory: u64, disk: f64, threads| ProcessInfo {
        pid,
        ppid,
        uid: 1000,
        name: name.to_owned(),
        state: b'S',
        cpu,
        memory,
        gpu: -1.0,
        disk,
        threads,
        app: String::new(),
    };
    const MIB: u64 = 1 << 20;
    let mut data = Data {
        status: Status::Running,
        summary: Some(Summary {
            collector: None,
            seq: 4000,
            tick_ms: 1000,
            cpu: 23.4,
            cpu_threads: threads.len() as u32,
            cpu_cores: Some(12),
            cpu_model: Some("AMD Ryzen 9 7900X 12-Core Processor".to_owned()),
            freq_mhz: Some(4210.0),
            freq_max_mhz: Some(4870.0),
            cpu_temp: Some(61.2),
            mem_used: 26_100 * MIB,
            mem_total: 64 * 1024 * MIB,
            mem_free: Some(17_900 * MIB),
            swap_used: 310 * MIB,
            swap_total: 8 * 1024 * MIB,
            net_down: Some(12_400_000.0),
            net_up: Some(800_000.0),
            net_peak: Some((48_000_000.0, 11_000_000.0)),
            disk_read: Some(8_900_000.0),
            disk_write: Some(2_300_000.0),
            load: Some([3.42, 2.87, 2.11]),
            uptime: Some(3 * 86_400 + 4 * 3600 + 1260),
            processes: Some(412),
            threads: Some(3948),
            collector_cpu: 0.3,
            collector_rss: 9 * MIB,
            history_seconds: 3600,
            gpu: Some(Gpu {
                load: 38.0,
                name: "NVIDIA GeForce RTX 4070 Ti SUPER".to_owned(),
                source: "NVML".to_owned(),
                encoder: Some(0.0),
                mem_used: Some(6_650 * MIB),
                mem_total: Some(16_376 * MIB),
                temp: Some(54.0),
                power: Some(142.0),
                power_limit: Some(285.0),
                clock_mhz: Some(2610.0),
                fan: Some(38.0),
            }),
        }),
        cpu: wave(3600, 23.4, 48.0, 0.0),
        mem: wave(3600, 39.83, 2.3, 3.0),
        swap: wave(3600, 3.8, 0.2, 5.0),
        net_down: wave(3600, 12_400_000.0, 15_000_000.0, 7.0),
        net_up: wave(3600, 800_000.0, 700_000.0, 11.0),
        disk_read: wave(3600, 8_900_000.0, 18_000_000.0, 13.0),
        disk_write: wave(3600, 2_300_000.0, 4_000_000.0, 19.0),
        gpu: wave(3600, 38.0, 46.0, 17.0),
        gpu_mem: wave(3600, 41.0, 2.0, 23.0),
        threads: threads.clone(),
        thread_history: threads
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                wave(
                    60,
                    t as f32,
                    (t as f32).min(100.0 - t as f32) * 0.8,
                    i as f32 * 9.0,
                )
            })
            .collect(),
        thread_history_full: true,
        disks: vec![
            DiskInfo {
                name: "nvme0n1".to_owned(),
                model: "Samsung SSD 990 PRO 2TB".to_owned(),
                read: 8_400_000.0,
                write: 2_100_000.0,
                busy: 14.0,
                size: 2_000_398_934_016,
            },
            DiskInfo {
                name: "sda".to_owned(),
                model: "WDC WD40EFRX-68N32N0".to_owned(),
                read: 500_000.0,
                write: 200_000.0,
                busy: 3.0,
                size: 4_000_787_030_016,
            },
        ],
        filesystems: Some(vec![
            FilesystemInfo {
                device: "nvme0n1p3".to_owned(),
                fstype: "btrfs".to_owned(),
                mounts: vec!["/".to_owned(), "/home".to_owned()],
                used: 1_210_000_000_000,
                total: 1_990_000_000_000,
                available: 780_000_000_000,
            },
            FilesystemInfo {
                device: "nvme0n1p2".to_owned(),
                fstype: "ext4".to_owned(),
                mounts: vec!["/boot".to_owned()],
                used: 410_000_000,
                total: 1_020_000_000,
                available: 540_000_000,
            },
            FilesystemInfo {
                device: "nvme0n1p1".to_owned(),
                fstype: "vfat".to_owned(),
                mounts: vec!["/boot/efi".to_owned()],
                used: 19_000_000,
                total: 627_000_000,
                available: 608_000_000,
            },
            FilesystemInfo {
                device: "sda1".to_owned(),
                fstype: "ext4".to_owned(),
                mounts: vec!["/mnt/archive".to_owned()],
                used: 3_620_000_000_000,
                total: 3_940_000_000_000,
                available: 123_000_000_000,
            },
        ]),
        interfaces: vec![
            InterfaceInfo {
                name: "enp6s0".to_owned(),
                kind: "wired".to_owned(),
                state: "up".to_owned(),
                down: 12_400_000.0,
                up: 800_000.0,
                rx_total: 84_200_000_000,
                tx_total: 6_100_000_000,
                addresses: vec!["192.168.1.20".to_owned(), "2001:db8::20".to_owned()],
            },
            InterfaceInfo {
                name: "wlan0".to_owned(),
                kind: "wireless".to_owned(),
                state: "down".to_owned(),
                down: 0.0,
                up: 0.0,
                rx_total: 0,
                tx_total: 0,
                addresses: vec![],
            },
            InterfaceInfo {
                name: "virbr0".to_owned(),
                kind: "virtual".to_owned(),
                state: "down".to_owned(),
                down: 0.0,
                up: 0.0,
                rx_total: 0,
                tx_total: 0,
                addresses: vec!["192.168.122.1".to_owned()],
            },
            InterfaceInfo {
                name: "tailscale0".to_owned(),
                kind: "virtual".to_owned(),
                state: "unknown".to_owned(),
                down: 2_100.0,
                up: 900.0,
                rx_total: 310_000_000,
                tx_total: 120_000_000,
                addresses: vec!["100.101.102.103".to_owned()],
            },
        ],
        sensors: sample_sensors(),
        recent: Default::default(),
        processes: vec![
            proc(
                "engine-editor",
                48211,
                1500,
                18.4,
                3174 * MIB,
                2_100_000.0,
                64,
            ),
            proc("rustc", 51907, 1500, 12.9, 1434 * MIB, 6_800_000.0, 18),
            proc("firefox", 3120, 1500, 6.2, 2765 * MIB, 200_000.0, 112),
            proc("Web Content", 3388, 3120, 3.1, 612 * MIB, 0.0, 28),
            proc("plasmashell", 1844, 1500, 2.1, 412 * MIB, -1.0, 31),
            proc("kwin_wayland", 1702, 1500, 1.8, 268 * MIB, -1.0, 14),
            proc("zed", 22018, 1500, 1.4, 640 * MIB, 100_000.0, 41),
            proc("Web Content", 3402, 3120, 1.2, 388 * MIB, 0.0, 26),
            proc("GPU Process", 3201, 3120, 0.9, 204 * MIB, 0.0, 19),
            proc("zed-editor", 22030, 22018, 0.7, 120 * MIB, 0.0, 9),
            proc("pipewire", 1611, 1500, 0.6, 38 * MIB, -1.0, 4),
            proc("Web Content", 3460, 3120, 0.4, 141 * MIB, 0.0, 22),
            proc("kounter-collector", 1655, 1500, 0.3, 9 * MIB, 0.0, 3),
            proc(
                "plasma-browser-integration",
                1850,
                1844,
                0.2,
                30 * MIB,
                0.0,
                6,
            ),
            proc("baloo_file", 1903, 1500, 0.1, 52 * MIB, 400_000.0, 2),
            proc("systemd", 1500, 1, 0.0, 12 * MIB, 0.0, 1),
            proc("systemd", 1, 0, 0.0, 14 * MIB, -1.0, 1),
        ]
        .into_iter()
        .map(|mut p| {
            p.gpu = match p.name.as_str() {
                "engine-editor" => 31.0,
                "GPU Process" => 4.0,
                "kwin_wayland" => 2.0,
                "plasmashell" | "firefox" | "zed" => 0.0,
                _ => -1.0,
            };
            p
        })
        .collect(),
        processes_filter: String::new(),
        detail: Some(Detail {
            pid: 3120,
            ppid: 1500,
            parent_name: Some("systemd".to_owned()),
            uid: 1000,
            user: "alex".to_owned(),
            name: "firefox".to_owned(),
            cmdline: "/usr/lib64/firefox/firefox --name firefox".to_owned(),
            app: "org.mozilla.firefox".to_owned(),
            state: b'S',
            nice: 0,
            threads: 112,
            tids: vec![3120],
            start_time: Some(1_796_550_840),
            cpu: 6.2,
            cpu_history: wave(60, 5.0, 2.5, 5.0).last(60),
            memory: 2765 * MIB,
            pss: Some(2900 * MIB),
            read: Some(200_000.0),
            write: Some(41_000.0),
            gpu: Some(0.0),
            gpu_memory: Some(310 * MIB),
        }),
        detail_pid: Some(3120),
    };
    // A couple of minutes of each disk's, interface's and sensor's readings.
    let n = 120;
    let swing = |i: usize, seed: f32| {
        let t = i as f32 + seed;
        ((t * 0.21).sin() * 0.6 + (t * 0.057).sin() * 0.3 + (t * 0.83).sin() * 0.1) as f64
    };
    for i in 0..n {
        data.recent.begin(i as u64);
        for (k, d) in data.disks.iter().enumerate() {
            let s = swing(i, k as f32 * 7.0);
            data.recent
                .push_pair(&d.name, d.read * (1.0 + 0.7 * s), d.write * (1.0 + 0.6 * s));
        }
        for (k, it) in data.interfaces.iter().enumerate() {
            let s = swing(i, k as f32 * 5.0);
            data.recent
                .push_pair(&it.name, it.down * (1.0 + 0.5 * s), it.up * (1.0 + 0.4 * s));
        }
        for (k, sensor) in data.sensors.iter().enumerate() {
            let s = swing(i, k as f32 * 3.0);
            data.recent
                .push(&sensor.id, sensor.value * (1.0 + 0.04 * s));
        }
    }
    let _ = page;
    data
}

fn sample_sensors() -> Vec<SensorInfo> {
    let s = |chip: &str, label: &str, kind: &str, value: f64, high: f64| SensorInfo {
        chip: chip.to_owned(),
        label: label.to_owned(),
        kind: kind.to_owned(),
        id: format!("{chip}/{label}"),
        value,
        high,
    };
    vec![
        s("CPU (k10temp)", "Tctl", "temperature", 61.2, -1.0),
        s("CPU (k10temp)", "Tccd1", "temperature", 55.8, -1.0),
        s("CPU (k10temp)", "Tccd2", "temperature", 52.1, -1.0),
        s(
            "NVIDIA GeForce RTX 4070 Ti SUPER",
            "GPU",
            "temperature",
            54.0,
            90.0,
        ),
        s(
            "NVIDIA GeForce RTX 4070 Ti SUPER",
            "Power",
            "power",
            142.0,
            285.0,
        ),
        s("nct6799", "CPU fan", "fan", 1180.0, -1.0),
        s("nct6799", "Pump", "fan", 2410.0, -1.0),
        s("nct6799", "System fan 1", "fan", 860.0, -1.0),
        s("nct6799", "System fan 2", "fan", 0.0, -1.0),
        s("nct6799", "SYSTIN", "temperature", 36.0, 115.0),
        s("nct6799", "Vcore", "voltage", 1.21, -1.0),
        s(
            "nvme0 (Samsung SSD 990 PRO 2TB)",
            "Composite",
            "temperature",
            71.9,
            84.8,
        ),
        s(
            "nvme0 (Samsung SSD 990 PRO 2TB)",
            "Sensor 2",
            "temperature",
            78.4,
            84.8,
        ),
        s("Network (r8169)", "temp1", "temperature", 47.0, 120.0),
        s("spd5118", "temp1", "temperature", 42.5, 85.0),
    ]
}
