//! Render the window off screen to a PNG, without opening anything on the desktop.
//!
//!     cargo run -p kounter --features test-support --example screenshot -- \
//!         [--live] [--processes | --settings] [--accent RRGGBB] <out.png>
//!
//! By default it draws made-up readings, so the picture is the same every time. `--live`
//! asks the running collector instead. `--processes` shows the Processes screen, with the
//! busiest process (or firefox, in the made-up readings) selected and expanded; `--settings`
//! shows the Settings page. `--accent` draws with another accent color.

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use kounter::client::{self, Data, Detail, Gpu, Processes, Series, Status, Summary, Want};
use kounter::ui::Page;
use kounter_proto::{KounterProxy, ProcessInfo};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut live = false;
    let mut processes = false;
    let mut settings = false;
    let mut accent = None;
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--live" => live = true,
            "--processes" => processes = true,
            "--settings" => settings = true,
            "--accent" => {
                let hex = args.next().ok_or("--accent needs a color")?;
                accent = Some(u32::from_str_radix(hex.trim_start_matches('#'), 16)?);
            }
            path => out = Some(path.to_owned()),
        }
    }
    let out = out.ok_or(
        "usage: screenshot [--live] [--processes | --settings] [--accent RRGGBB] <out.png>",
    )?;
    let data = if live {
        live_data(processes)?
    } else {
        sample_data()
    };
    let select = if processes { data.detail_pid } else { None };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(gpui_kit_assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        kounter::init(cx);
        if let Some(hex) = accent {
            kounter::theme::set_accent(hex, cx);
        }
    });
    let window = cx.open_window(size(px(1280.), px(960.)), |window, cx| {
        let view = cx.new(|cx| {
            let mut view = kounter::ui::Kounter::with_data(data, window, cx);
            if !live {
                view.set_hostname("workstation");
            }
            if processes {
                view.go(Page::Processes, window, cx);
                if let Some(pid) = select {
                    view.select(pid, true, cx);
                }
            } else if settings {
                view.go(Page::Settings, window, cx);
            }
            view
        });
        kounter::root(view, window, cx)
    })?;
    cx.simulate_window_scale_factor_change(window.into(), 2.0);
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into())?;
    image.save(&out)?;
    println!("wrote {out} ({}×{})", image.width(), image.height());
    Ok(())
}

fn live_data(all: bool) -> zbus::Result<Data> {
    zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let proxy = KounterProxy::new(&conn).await?;
        let want = Want {
            processes: if all {
                Processes::All
            } else {
                Processes::Top(7)
            },
            ..Want::default()
        };
        // Ask twice: the first request for processes only starts the collector's scans.
        let mut data = Data::default();
        data.apply(client::fetch(proxy.clone(), want.clone()).await?);
        let mut ticks = futures_util::StreamExt::boxed(proxy.receive_tick().await?);
        futures_util::StreamExt::next(&mut ticks).await;
        futures_util::StreamExt::next(&mut ticks).await;
        let want = Want {
            last_seq: data.last_seq(),
            last_tick: data.last_tick(),
            ..want
        };
        data.apply(client::fetch(proxy.clone(), want).await?);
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

/// Smooth made-up readings in the ranges a busy desktop shows.
fn sample_data() -> Data {
    let wave = |n: usize, base: f32, amp: f32, seed: f32| -> Series {
        (0..n)
            .map(|i| {
                let t = i as f32 + seed;
                base + amp
                    * ((t * 0.21).sin() * 0.6 + (t * 0.057).sin() * 0.3 + (t * 0.83).sin() * 0.1)
            })
            .collect()
    };
    let threads = [
        64., 12., 48., 7., 31., 3., 82., 22., 9., 15., 5., 41., 27., 2., 58., 11., 6., 19., 36.,
        4., 72., 8., 14., 25.,
    ];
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
    Data {
        status: Status::Running,
        summary: Some(Summary {
            seq: 4000,
            tick_ms: 1000,
            cpu: 23.4,
            cpu_threads: 24,
            cpu_cores: Some(12),
            cpu_model: Some("AMD Ryzen 9 7900X 12-Core Processor".to_owned()),
            freq_mhz: Some(4210.0),
            freq_max_mhz: Some(4870.0),
            cpu_temp: Some(61.2),
            mem_used: 26_100 * MIB,
            mem_total: 64 * 1024 * MIB,
            swap_used: 0,
            swap_total: 8 * 1024 * MIB,
            net_down: Some(12_400_000.0),
            net_up: Some(800_000.0),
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
        cpu: wave(3600, 24.0, 18.0, 0.0),
        mem: wave(3600, 40.0, 1.0, 3.0),
        net_down: wave(3600, 9_000_000.0, 5_000_000.0, 7.0),
        net_up: wave(3600, 700_000.0, 300_000.0, 11.0),
        gpu: wave(3600, 36.0, 14.0, 17.0),
        threads: threads.to_vec(),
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
    }
}
