//! Kounter's desktop app: a view of what the collector serves on the session bus. It reads
//! nothing from `/proc` or `/sys` itself.

pub mod actions;
pub mod client;
pub mod format;
pub mod graph;
pub mod instance;
pub mod procs;
pub mod settings;
pub mod theme;
pub mod ui;

use gpui::{
    App, AppContext as _, Bounds, Entity, Pixels, Size, TitlebarOptions, Window, WindowBounds,
    WindowDecorations, WindowOptions, px, size,
};
use gpui_component::{Root, TitleBar};

/// The desktop entry's name and the Wayland app ID, so KWin matches the window to its icon.
pub const APP_ID: &str = "io.github.iamkaf.Kounter";

/// Set up GPUI Component, the fonts and the theme.
pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    theme::init(cx);
}

/// The window's visible size when it opens, if the screen has room.
const WINDOW_SIZE: Size<Pixels> = size(px(1040.), px(740.));

/// The transparent margin gpui-component's window border keeps around the frame for its shadow
/// and resize band. The size a window opens at includes it; the minimum size doesn't.
const SHADOW: Pixels = px(20.);

/// Options for the main window, opening at `saved` (the size it was left at) if given.
pub fn window_options(saved: Option<(f32, f32)>, cx: &App) -> WindowOptions {
    let min = size(px(560.), px(500.));
    let mut opening = saved.map_or(
        size(
            WINDOW_SIZE.width + SHADOW * 2.,
            WINDOW_SIZE.height + SHADOW * 2.,
        ),
        |(w, h)| size(px(w).max(min.width), px(h).max(min.height)),
    );
    if let Some(display) = cx.primary_display() {
        let screen = display.bounds().size;
        opening.width = opening.width.min(screen.width);
        opening.height = opening.height.min(screen.height);
    }
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, opening, cx))),
        window_min_size: Some(min),
        app_id: Some(APP_ID.to_owned()),
        // The title bar holds the filter and draws its own window buttons.
        window_decorations: Some(WindowDecorations::Client),
        titlebar: Some(TitlebarOptions {
            title: Some("Kounter".into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// The window's root: gpui-component's `Root` (overlays, window border) around Kounter's view.
pub fn root(view: Entity<ui::Kounter>, window: &mut Window, cx: &mut App) -> Entity<Root> {
    cx.new(|cx| Root::new(view, window, cx))
}

/// Set by `KOUNTER_TIMING=1`: report startup times and the window's decorations on stderr,
/// for docs/perf.md.
pub fn timing() -> Option<std::time::Instant> {
    static START: std::sync::OnceLock<Option<std::time::Instant>> = std::sync::OnceLock::new();
    *START.get_or_init(|| std::env::var_os("KOUNTER_TIMING").map(|_| std::time::Instant::now()))
}

/// With `KOUNTER_TIMING` set, print how long since `run` started, and the wall-clock time so a
/// launcher can add the time before `main`.
pub fn report(what: &str) {
    if let Some(start) = timing() {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        eprintln!(
            "kounter timing: {what} at {:.1} ms (epoch {:.3})",
            start.elapsed().as_secs_f64() * 1000.0,
            epoch.as_secs_f64()
        );
    }
}

pub fn run() {
    timing();
    let activations = match instance::claim() {
        Ok(instance::Claim::Shown) => return,
        Ok(instance::Claim::First(i)) => Some(i),
        // Without a session bus there is no collector either; open anyway and say so.
        Err(e) => {
            eprintln!(
                "kounter: could not claim {}: {e}",
                kounter_proto::APP_BUS_NAME
            );
            None
        }
    };
    report("bus name claimed");
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            report("platform ready");
            gpui_component::init(cx);
            report("components ready");
            theme::init(cx);
            report("theme and fonts ready");
            let saved = settings::Settings::load().window;
            let opened = cx.open_window(window_options(saved, cx), |window, cx| {
                report("window created");
                let view = cx.new(|cx| ui::Kounter::new(window, cx));
                root(view, window, cx)
            });
            // GPUI cancels a pending open when its task is dropped. Keep the bus name
            // while it opens so a second launch can queue an activation.
            cx.spawn(async move |cx| {
                let handle = match opened.await {
                    Ok(handle) => handle,
                    Err(e) => {
                        eprintln!("kounter: could not open a window: {e}");
                        cx.update(|cx| cx.quit());
                        return;
                    }
                };
                report("window opened");
                if let Some(mut instance) = activations {
                    while instance.activated().await {
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                    }
                }
            })
            .detach();
        });
}

gpui_kit_assets::icon_assets!(
    Icons,
    [
        ListTree,
        LayoutDashboard,
        ListFilter,
        Play,
        Pause,
        Gpu,
        Thermometer,
        Fan,
        Zap,
        Activity,
        Wifi,
        EthernetPort
    ]
);

/// The icons gpui-component brings, and the few more Kounter's pages use.
pub struct Assets;

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match Icons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        let mut all = Icons.list(path)?;
        all.extend(gpui_kit_assets::Assets.list(path)?);
        Ok(all)
    }
}
