//! Render the window off screen to a PNG, without opening anything on the desktop.
//!
//!     cargo run -p kounter --features test-support --example screenshot -- [--live] <out.png>
//!
//! By default it draws made-up readings, so the picture is the same every time. `--live`
//! asks the running collector instead.

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use kounter::client::{self, Data, Series, Status, Summary, Want};
use kounter_proto::{KounterProxy, ProcessInfo};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut live = false;
    let mut out = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--live" => live = true,
            path => out = Some(path.to_owned()),
        }
    }
    let out = out.ok_or("usage: screenshot [--live] <out.png>")?;
    let data = if live { live_data()? } else { sample_data() };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(gpui_kit_assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(kounter::init);
    let window = cx.open_window(size(px(1280.), px(960.)), |window, cx| {
        let view = cx.new(|cx| kounter::ui::Kounter::with_data(data, window, cx));
        kounter::root(view, window, cx)
    })?;
    cx.simulate_window_scale_factor_change(window.into(), 2.0);
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into())?;
    image.save(&out)?;
    println!("wrote {out} ({}×{})", image.width(), image.height());
    Ok(())
}

fn live_data() -> zbus::Result<Data> {
    zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        let proxy = KounterProxy::new(&conn).await?;
        let want = Want {
            processes: 7,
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
            ..want
        };
        data.apply(client::fetch(proxy, want).await?);
        Ok(data)
    })
}

/// Smooth made-up readings in the ranges the mockups show.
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
    let proc = |name: &str, pid, cpu, memory: u64, disk: f64| ProcessInfo {
        pid,
        ppid: 1,
        uid: 1000,
        name: name.to_owned(),
        state: b'S',
        cpu,
        memory,
        gpu: -1.0,
        disk,
        threads: 12,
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
            collector_cpu: 0.3,
            collector_rss: 9 * MIB,
            history_seconds: 3600,
        }),
        cpu: wave(3600, 24.0, 18.0, 0.0),
        mem: wave(3600, 40.0, 1.0, 3.0),
        net_down: wave(3600, 9_000_000.0, 5_000_000.0, 7.0),
        net_up: wave(3600, 700_000.0, 300_000.0, 11.0),
        threads: threads.to_vec(),
        top: vec![
            proc("engine-editor", 48211, 18.4, 3174 * MIB, 2_100_000.0),
            proc("rustc", 51907, 12.9, 1434 * MIB, 6_800_000.0),
            proc("firefox", 3120, 6.2, 2765 * MIB, 200_000.0),
            proc("plasmashell", 1844, 2.1, 412 * MIB, -1.0),
            proc("kwin_wayland", 1702, 1.8, 268 * MIB, -1.0),
            proc("zed", 22018, 1.4, 640 * MIB, 100_000.0),
            proc("kounter-collector", 1655, 0.3, 9 * MIB, 0.0),
        ],
    }
}
