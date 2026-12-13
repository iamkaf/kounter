//! `kounter-tray`: Kounter's CPU, memory and GPU load as tray icons (StatusNotifierItems),
//! for panels without the Kounter widget. Each icon is redrawn once a second from the
//! collector's `Summary()`; clicking one opens the app.

mod icons;

use kounter_proto::{KounterProxy, metric, summary};
use ksni::blocking::TrayMethods as _;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::OwnedVariant;

const USAGE: &str = "usage: kounter-tray [--only cpu,memory,gpu] [--version]

Shows CPU, memory and GPU load as tray icons. Needs the Kounter collector on the session bus.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Cpu,
    Memory,
    Gpu,
}

impl Kind {
    fn slug(self) -> &'static str {
        match self {
            Kind::Cpu => "cpu",
            Kind::Memory => "memory",
            Kind::Gpu => "gpu",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Kind::Cpu => "CPU",
            Kind::Memory => "Memory",
            Kind::Gpu => "GPU",
        }
    }
}

/// What one icon shows.
#[derive(Debug, Clone, Default)]
struct Reading {
    /// CPU: the last few seconds, percent. Memory and GPU: one value, 0 to 1.
    values: Vec<f64>,
    /// The tooltip's text; also says when the collector isn't there.
    text: String,
}

struct Item {
    kind: Kind,
    reading: Reading,
    proxy: Option<KounterProxy<'static>>,
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        format!("kounter-{}", self.kind.slug())
    }

    fn title(&self) -> String {
        format!("Kounter {}", self.kind.title())
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [24, 48]
            .into_iter()
            .map(|size| {
                let v = &self.reading.values;
                let p = match self.kind {
                    Kind::Cpu => icons::bars(size, v),
                    Kind::Memory => icons::fill(size, v.first().copied().unwrap_or(0.0)),
                    Kind::Gpu => icons::ring(size, v.first().copied().unwrap_or(0.0)),
                };
                ksni::Icon {
                    width: size as i32,
                    height: size as i32,
                    data: p.data,
                }
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.kind.title().to_owned(),
            description: self.reading.text.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        show_app(self.proxy.clone());
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Open Kounter".into(),
                icon_name: "utilities-system-monitor".into(),
                activate: Box::new(|t: &mut Self| show_app(t.proxy.clone())),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Quit tray icons".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_: &mut Self| std::process::exit(0)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Ask the collector to raise or start the app. Off the tray's own thread, which must keep
/// answering the panel.
fn show_app(proxy: Option<KounterProxy<'static>>) {
    if let Some(proxy) = proxy {
        std::thread::spawn(move || {
            if let Err(e) = zbus::block_on(proxy.show_app()) {
                eprintln!("kounter-tray: ShowApp failed: {e}");
            }
        });
    }
}

/// The icons to show, and whether they were asked for by name.
fn parse_args() -> Result<(Vec<Kind>, bool), String> {
    let mut kinds = vec![Kind::Cpu, Kind::Memory, Kind::Gpu];
    let mut chosen = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--only" => {
                let list = args.next().ok_or("--only needs a list")?;
                chosen = true;
                kinds = list
                    .split(',')
                    .map(|s| match s.trim() {
                        "cpu" => Ok(Kind::Cpu),
                        "memory" | "mem" => Ok(Kind::Memory),
                        "gpu" => Ok(Kind::Gpu),
                        other => Err(format!("unknown icon {other:?}")),
                    })
                    .collect::<Result<_, _>>()?;
            }
            "-h" | "--help" => return Err(String::new()),
            "-V" | "--version" => {
                println!("kounter-tray {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok((kinds, chosen))
}

fn main() {
    let (kinds, chosen) = match parse_args() {
        Ok(k) => k,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("kounter-tray: {e}");
            }
            eprintln!("{USAGE}");
            std::process::exit(if e.is_empty() { 0 } else { 2 });
        }
    };
    let proxy = zbus::block_on(async {
        let conn = zbus::Connection::session().await?;
        KounterProxy::new(&conn).await
    });
    let proxy = match proxy {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("kounter-tray: no session bus: {e}");
            std::process::exit(1);
        }
    };

    let mut handles = Vec::new();
    for kind in kinds {
        let item = Item {
            kind,
            reading: Reading {
                values: Vec::new(),
                text: "Waiting for the collector…".into(),
            },
            proxy: proxy.clone(),
        };
        // The panel may start after the tray (at login, or when Plasma restarts): wait for
        // it rather than exit.
        match item.assume_sni_available(true).spawn() {
            Ok(h) => handles.push((kind, h)),
            Err(e) => {
                eprintln!("kounter-tray: no tray to show icons in: {e}");
                std::process::exit(1);
            }
        }
    }

    let tick = Duration::from_secs(1);
    let mut next = Instant::now();
    loop {
        let readings = proxy.as_ref().map(read);
        // Without a GPU the collector can read, an empty ring says nothing: drop it, unless
        // it was asked for by name.
        if !chosen
            && let Some(Ok(r)) = &readings
            && !r.contains_key(&Kind::Gpu)
            && let Some(i) = handles.iter().position(|(k, _)| *k == Kind::Gpu)
        {
            let (_, gpu) = handles.remove(i);
            gpu.shutdown();
        }
        for (kind, handle) in &handles {
            let r = match &readings {
                Some(Ok(r)) => r.get(kind).cloned().unwrap_or_else(|| Reading {
                    values: Vec::new(),
                    text: "No GPU the collector can read".into(),
                }),
                Some(Err(e)) => Reading {
                    values: Vec::new(),
                    text: format!("The Kounter collector isn't answering ({e})"),
                },
                None => Reading::default(),
            };
            handle.update(|t| t.reading = r);
        }
        next += tick;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
    }
}

/// One round of calls to the collector: what each icon shows.
fn read(proxy: &KounterProxy<'static>) -> zbus::Result<HashMap<Kind, Reading>> {
    zbus::block_on(async {
        let s = proxy.summary().await?;
        let cpu = proxy.history(metric::CPU, 5).await.unwrap_or_default();
        Ok(readings(&s, cpu))
    })
}

fn readings(s: &HashMap<String, OwnedVariant>, cpu: Vec<f64>) -> HashMap<Kind, Reading> {
    let f64 = |k: &str| s.get(k).and_then(|v| v.downcast_ref::<f64>().ok());
    let u64 = |k: &str| s.get(k).and_then(|v| v.downcast_ref::<u64>().ok());
    let gib = |b: u64| b as f64 / (1u64 << 30) as f64;
    let mut out = HashMap::new();
    let now = f64(summary::CPU).unwrap_or(0.0);
    let mut text = format!("{now:.0}%");
    if let Some(t) = f64(summary::CPU_TEMP) {
        text.push_str(&format!(" · {t:.0} °C"));
    }
    out.insert(
        Kind::Cpu,
        Reading {
            // Pad to five bars so a just-started collector doesn't draw two fat ones.
            values: std::iter::repeat_n(0.0, 5usize.saturating_sub(cpu.len()))
                .chain(cpu)
                .collect(),
            text,
        },
    );
    if let (Some(used), Some(total)) = (u64(summary::MEM_USED), u64(summary::MEM_TOTAL))
        && total > 0
    {
        out.insert(
            Kind::Memory,
            Reading {
                values: vec![used as f64 / total as f64],
                text: format!("{:.1} of {:.0} GiB in use", gib(used), gib(total)),
            },
        );
    }
    if let Some(load) = f64(summary::GPU) {
        let mut text = format!("{load:.0}%");
        if let Some(t) = f64(summary::GPU_TEMP) {
            text.push_str(&format!(" · {t:.0} °C"));
        }
        if let (Some(used), Some(total)) = (u64(summary::GPU_MEM_USED), u64(summary::GPU_MEM_TOTAL))
        {
            text.push_str(&format!(" · VRAM {:.1} / {:.0} GiB", gib(used), gib(total)));
        }
        out.insert(
            Kind::Gpu,
            Reading {
                values: vec![load / 100.0],
                text,
            },
        );
    }
    out
}
