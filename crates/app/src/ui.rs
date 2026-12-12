//! The window: title bar, sidebar and the page it selects.

mod cpu;
mod devices;
mod kit;
mod memory;
mod overview;
mod preferences;
mod processes;

use crate::client::{self, Data, Processes, Status, Want};
use crate::format;
use crate::theme::*;
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, ParentElement,
    PathBuilder, PathStyle, Render, SharedString, StatefulInteractiveElement, StrokeOptions,
    Styled, Subscription, Task, WeakEntity, Window, canvas, div, point, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::table::{TableDelegate as _, TableEvent, TableState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, IconName, Sizable as _, TitleBar};
use gpui_kit_assets::IconName as Lucide;
use kit::{DASH, card, tabular};
use kounter_proto::{KounterProxy, ProcessInfo, sort};
use processes::{Pane, ProcessTable, ProcessesState, reselect};
use std::time::Duration;

/// The details pane's states, for tests.
pub mod processes_pane {
    pub use super::processes::Pane;
}

/// Rows in the Overview's process table.
const TOP_ROWS: u32 = 6;
/// Rows in the process tables of the CPU, Memory, GPU and Disks pages.
const PAGE_ROWS: u32 = 8;
/// How long to wait for a Tick before asking the collector directly.
const TICK_TIMEOUT: Duration = Duration::from_secs(6);
/// How long to wait before trying again to reach a collector that didn't answer.
const RETRY: Duration = Duration::from_secs(2);
/// How long a call to the collector may take: past it, the collector counts as not answering.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// How often to look for a new Plasma accent.
const ACCENT_POLL: Duration = Duration::from_secs(2);
/// The sidebar's width, and its width with icons only, in windows narrower than `NARROW`.
const SIDEBAR_WIDTH: f32 = 216.;
const SIDEBAR_ICONS: f32 = 60.;
const NARROW: f32 = 1200.;

/// Whether the sidebar shows icons only.
fn narrow(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < NARROW
}

fn sidebar_width(window: &Window) -> f32 {
    if narrow(window) {
        SIDEBAR_ICONS
    } else {
        SIDEBAR_WIDTH
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Processes,
    Cpu,
    Memory,
    Gpu,
    Disks,
    Network,
    Sensors,
    Settings,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::Overview,
        Page::Processes,
        Page::Cpu,
        Page::Memory,
        Page::Gpu,
        Page::Disks,
        Page::Network,
        Page::Sensors,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Processes => "Processes",
            Page::Cpu => "CPU",
            Page::Memory => "Memory",
            Page::Gpu => "GPU",
            Page::Disks => "Disks",
            Page::Network => "Network",
            Page::Sensors => "Sensors",
            Page::Settings => "Settings",
        }
    }

    fn icon(self) -> Lucide {
        match self {
            Page::Overview => Lucide::LayoutDashboard,
            Page::Processes => Lucide::ListTree,
            Page::Cpu => Lucide::Cpu,
            Page::Memory => Lucide::MemoryStick,
            Page::Gpu => Lucide::Gpu,
            Page::Disks => Lucide::HardDrive,
            Page::Network => Lucide::Network,
            Page::Sensors => Lucide::Thermometer,
            Page::Settings => Lucide::Settings,
        }
    }
}

/// The span of the history graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Minute,
    FiveMinutes,
    Hour,
}

impl Range {
    const ALL: [Range; 3] = [Range::Minute, Range::FiveMinutes, Range::Hour];

    fn seconds(self) -> u32 {
        match self {
            Range::Minute => 60,
            Range::FiveMinutes => 300,
            Range::Hour => 3600,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Range::Minute => "60 s",
            Range::FiveMinutes => "5 min",
            Range::Hour => "1 h",
        }
    }
}

pub struct Kounter {
    data: Data,
    page: Page,
    range: Range,
    filter: Entity<InputState>,
    focus: FocusHandle,
    /// False while the compositor isn't showing the window: no fetching then.
    visible: bool,
    hostname: SharedString,
    uid: u32,
    table: Entity<TableState<ProcessTable>>,
    processes: ProcessesState,
    /// Set once the feed reaches the collector, for requests between ticks.
    proxy: Option<KounterProxy<'static>>,
    settings: crate::settings::Settings,
    /// Whether settings changes are saved: not for views made by tests and screenshots.
    persist: bool,
    /// Plasma's accent, whether or not it is followed, and when kdeglobals last changed.
    system_accent: Option<u32>,
    kdeglobals_seen: Option<std::time::SystemTime>,
    /// An update rate asked of the collector that its summaries don't show yet.
    pending_tick: Option<u32>,
    _page: Option<Task<()>>,
    _detail: Option<Task<()>>,
    _feed: Option<Task<()>>,
    _set_tick: Option<Task<()>>,
    _accent: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Kounter {
    /// The window's view, fed by the collector on the session bus.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::with_data(Data::default(), window, cx);
        if crate::timing().is_some() {
            window.on_next_frame(|window, _| {
                crate::report(&format!(
                    "first frame (decorations {:?})",
                    window.window_decorations()
                ));
            });
        }
        this._feed = Some(cx.spawn(async move |this, cx| run_feed(this, cx).await));
        this.settings = crate::settings::Settings::load();
        this.persist = true;
        this.check_system_accent(cx);
        this.apply_accent(cx);
        // Notice a new Plasma accent: kdeglobals is small, but only re-read when it changes.
        this._accent = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ACCENT_POLL).await;
                let gone = this
                    .update(cx, |t, cx| {
                        if t.visible && t.check_system_accent(cx) {
                            t.apply_accent(cx);
                        }
                    })
                    .is_err();
                if gone {
                    return;
                }
            }
        }));
        this
    }

    /// A view showing fixed `data`, for screenshots and tests.
    pub fn with_data(data: Data, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter processes…"));
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        let table = cx.new(|cx| {
            TableState::new(ProcessTable::new(uid), window, cx)
                .col_movable(false)
                .sortable(true)
        });
        let subscriptions = vec![
            cx.subscribe(&table, |this, table, event: &TableEvent, cx| {
                if let TableEvent::SelectRow(ix) = event {
                    let pid = table.read(cx).delegate().pid_at(*ix);
                    if pid.is_some() && pid != table.read(cx).delegate().selected {
                        table.update(cx, |t, _| t.delegate_mut().selected = pid);
                        this.processes.pane = Pane::Buttons;
                        this.refresh_detail(cx);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                // The collector filters: fetch the list for the new filter now.
                if matches!(event, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            cx.observe_window_visibility(window, |this, visibility, _, cx| {
                this.visible = visibility.is_visible();
                cx.notify();
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            data,
            page: Page::Overview,
            range: Range::Minute,
            filter,
            focus,
            visible: true,
            hostname: hostname().into(),
            uid,
            table,
            processes: ProcessesState::new(),
            proxy: None,
            settings: crate::settings::Settings::default(),
            persist: false,
            system_accent: None,
            kdeglobals_seen: None,
            pending_tick: None,
            _page: None,
            _detail: None,
            _feed: None,
            _set_tick: None,
            _accent: None,
            _subscriptions: subscriptions,
        }
    }

    /// Show `name` as the machine's name in the title bar.
    pub fn set_hostname(&mut self, name: impl Into<SharedString>) {
        self.hostname = name.into();
    }

    pub fn accent_setting(&self) -> crate::settings::Accent {
        self.settings.accent
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn range(&self) -> Range {
        self.range
    }

    pub fn filter_text(&self, cx: &App) -> String {
        self.filter.read(cx).value().to_string()
    }

    pub fn filter_focused(&self, window: &Window, cx: &App) -> bool {
        self.filter.read(cx).focus_handle(cx).is_focused(window)
    }

    fn want(&self, cx: &App) -> Option<Want> {
        if !self.visible {
            return None;
        }
        let mut want = Want {
            last_seq: self.data.last_seq(),
            last_tick: self.data.last_tick(),
            // Cheap, and read on every page so each disk's and interface's graph is already
            // drawn when its page opens.
            disks: true,
            interfaces: true,
            ..Want::default()
        };
        match self.page {
            Page::Overview => want.processes = Processes::Top(TOP_ROWS, sort::CPU),
            Page::Processes => {
                want.processes = Processes::All;
                want.filter = self.filter.read(cx).value().to_string();
                want.detail = self.table.read(cx).delegate().selected;
            }
            Page::Cpu => {
                want.processes = Processes::Top(PAGE_ROWS, sort::CPU);
                want.thread_history = !self.data.thread_history_full;
            }
            Page::Memory => want.processes = Processes::Top(PAGE_ROWS, sort::MEMORY),
            Page::Gpu => want.processes = Processes::Top(PAGE_ROWS, sort::GPU),
            Page::Disks => want.processes = Processes::Top(PAGE_ROWS, sort::DISK),
            Page::Network => {}
            Page::Sensors => want.sensors = true,
            Page::Settings => {}
        }
        Some(want)
    }

    /// Show `page`.
    pub fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            // Drop keyboard focus from the old page, especially its process filter.
            self.focus.focus(window, cx);
            self.processes.pane = Pane::Buttons;
            // Another page's list would show for a tick.
            self.data.processes.clear();
            self.show_processes(cx);
            self.refresh(cx);
            cx.notify();
        }
    }

    /// Fetch what the page shows now rather than at the next tick.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        let Some(want) = self.want(cx) else {
            return;
        };
        let page = self.page;
        self._page = Some(cx.spawn(async move |this, cx| {
            let fetch = cx
                .background_executor()
                .spawn(async move { client::fetch_page(proxy, want).await });
            if let Ok(update) = fetch.await {
                let _ = this.update(cx, |t, cx| {
                    if t.page == page {
                        t.data.apply_page(update);
                        t.show_processes(cx);
                        cx.notify();
                    }
                });
            }
        }));
    }

    /// Take a tick's data.
    fn apply(&mut self, update: client::Update, cx: &mut Context<Self>) {
        self.data.apply(update);
        if self.pending_tick.is_some() && self.pending_tick == self.data.last_tick() {
            self.pending_tick = None;
        }
        self.show_processes(cx);
        cx.notify();
    }

    /// Hand the latest list to the process table.
    fn show_processes(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Processes || self.data.status != Status::Running {
            return;
        }
        // Fetched before the filter last changed: the list for the new one is on its way.
        if self.data.processes_filter != self.filter_text(cx) {
            return;
        }
        let list = self.data.processes.clone();
        let filter = self.data.processes_filter.clone();
        self.table.update(cx, |t, cx| {
            t.delegate_mut().set_processes(list, &filter);
            reselect(t, cx);
            cx.notify();
        });
    }

    /// Fetch the selected process's details now rather than at the next tick.
    fn refresh_detail(&mut self, cx: &mut Context<Self>) {
        let (Some(proxy), Some(pid)) =
            (self.proxy.clone(), self.table.read(cx).delegate().selected)
        else {
            return;
        };
        self._detail = Some(cx.spawn(async move |this, cx| {
            let fetch = cx
                .background_executor()
                .spawn(async move { client::detail(&proxy, pid).await });
            if let Ok(detail) = fetch.await {
                let _ = this.update(cx, |t, cx| {
                    if t.table.read(cx).delegate().selected == Some(pid) {
                        t.data.set_detail(pid, detail);
                        cx.notify();
                    }
                });
            }
        }));
    }

    /// Select a process in the table, and show its children if `expand`.
    pub fn select(&mut self, pid: u32, expand: bool, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let table = t.delegate_mut();
            if expand {
                table.opts.expanded.insert(pid);
            }
            table.selected = Some(pid);
            table.relayout();
            reselect(t, cx);
        });
        cx.notify();
    }

    /// Replace the process list (as if fetched with the filter in the box) and the selected
    /// process's details, as a tick would. For screenshots and tests, which have no collector.
    pub fn show(
        &mut self,
        processes: Vec<ProcessInfo>,
        detail: Option<client::Detail>,
        cx: &mut Context<Self>,
    ) {
        self.data.status = Status::Running;
        self.data.processes = processes;
        self.data.processes_filter = self.filter_text(cx);
        if let Some(d) = detail {
            let pid = d.pid;
            self.data.set_detail(pid, Some(d));
        }
        self.show_processes(cx);
        cx.notify();
    }

    /// Replace everything the view shows, as the feed would. For screenshots.
    pub fn set_data(&mut self, data: Data, cx: &mut Context<Self>) {
        self.data = data;
        self.show_processes(cx);
        cx.notify();
    }

    /// The PIDs in the process table, top to bottom.
    pub fn process_rows(&self, cx: &App) -> Vec<u32> {
        let t = self.table.read(cx).delegate();
        (0..t.rows_count(cx)).filter_map(|i| t.pid_at(i)).collect()
    }

    pub fn selected_process(&self, cx: &App) -> Option<u32> {
        self.table.read(cx).delegate().selected
    }

    pub fn pane(&self) -> Pane {
        self.processes.pane
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // `/` jumps to the filter, unless the filter already has the keyboard.
        let key = event.keystroke.key.as_str();
        if self.filter_focused(window, cx) {
            return;
        }
        if key == "/" {
            self.go(Page::Processes, window, cx);
            self.filter.update(cx, |f, cx| f.focus(window, cx));
            cx.stop_propagation();
        }
    }
}

/// Feed the view from the collector until the view goes away, reconnecting as needed.
async fn run_feed(this: WeakEntity<Kounter>, cx: &mut AsyncApp) {
    loop {
        let error = match feed(&this, cx).await {
            Ok(()) => return,
            Err(e) => e,
        };
        let status = Status::Unavailable(describe(&error));
        let gone = this
            .update(cx, |t, cx| {
                if t.data.status != status {
                    t.data.status = status;
                    cx.notify();
                }
            })
            .is_err();
        if gone {
            return;
        }
        cx.background_executor().timer(RETRY).await;
    }
}

/// Fetch once per Tick. Returns `Ok` when the view is gone and `Err` when the collector can't
/// be reached.
async fn feed(this: &WeakEntity<Kounter>, cx: &mut AsyncApp) -> zbus::Result<()> {
    let conn = zbus::connection::Builder::session()
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await?;
    let proxy = KounterProxy::new(&conn).await?;
    let mut ticks = proxy.receive_tick().await?;
    let stored = proxy.clone();
    if this.update(cx, |t, _| t.proxy = Some(stored)).is_err() {
        return Ok(());
    }
    loop {
        let Ok(want) = this.update(cx, |t, cx| t.want(cx)) else {
            return Ok(());
        };
        if let Some(want) = want {
            let update = cx
                .background_executor()
                .spawn(client::fetch(proxy.clone(), want))
                .await?;
            let applied = this.update(cx, |t, cx| {
                if t.data.summary.is_none() {
                    crate::report("first data");
                }
                t.apply(update, cx);
            });
            if applied.is_err() {
                return Ok(());
            }
        }
        // Wait for the next tick. If none comes, ask anyway: that finds a collector that died.
        let timeout = cx.background_executor().timer(TICK_TIMEOUT);
        if let Either::Left((None, _)) = select(ticks.next(), timeout).await {
            return Err(zbus::Error::Failure(
                "the collector stopped sending ticks".into(),
            ));
        }
    }
}

fn describe(e: &zbus::Error) -> String {
    use zbus::fdo::Error as Fdo;
    match e {
        zbus::Error::FDO(e) if matches!(**e, Fdo::ServiceUnknown(_) | Fdo::NameHasNoOwner(_)) => {
            "not running".to_owned()
        }
        zbus::Error::InputOutput(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            "not answering".to_owned()
        }
        zbus::Error::InputOutput(_) | zbus::Error::Address(_) => "no session bus".to_owned(),
        other => other.to_string(),
    }
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is valid for its whole length; gethostname writes at most that much.
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if ok {
        String::from_utf8_lossy(&buf[..len]).into_owned()
    } else {
        String::new()
    }
}

/// The pulse mark beside the name in the title bar.
fn logo() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, (), window, _| {
            let s = f32::from(bounds.size.width) / 24.0;
            let at = |x: f32, y: f32| point(bounds.left() + px(x * s), bounds.top() + px(y * s));
            let mut path =
                PathBuilder::stroke(px(2. * s)).with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: 2. * s,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..StrokeOptions::default()
                }));
            path.move_to(at(3., 12.));
            for (x, y) in [(7., 12.), (10., 4.), (14., 20.), (17., 12.), (21., 12.)] {
                path.line_to(at(x, y));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, hsla(ACCENT_CPU));
            }
        },
    )
    .size(px(20.))
    .flex_none()
}

// ---------------------------------------------------------------------------------------------
// Title bar and sidebar

impl Kounter {
    fn title_bar(&self) -> impl IntoElement {
        let brand = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .child(logo())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Kounter"),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(hsla(MUTED))
                    .max_w(px(220.))
                    .truncate()
                    .child(self.hostname.clone()),
            );
        let filter = (self.page == Page::Processes).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w(px(300.))
                .h(px(32.))
                .px(px(10.))
                .mr(px(12.))
                .bg(hsla(SURFACE))
                .border_1()
                .border_color(hsla(LINE))
                .rounded(CONTROL_RADIUS)
                .child(
                    Icon::new(IconName::Search)
                        .with_size(px(14.))
                        .text_color(hsla(MUTED)),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.filter)
                            .appearance(false)
                            .cleanable(true)
                            .aria_label("Filter processes"),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(hsla(MUTED))
                        .px(px(5.))
                        .border_1()
                        .border_color(hsla(KBD_LINE))
                        .rounded(px(4.))
                        .child("/"),
                )
        });
        TitleBar::new()
            .h(px(48.))
            .pl(px(18.))
            .child(brand)
            .children(filter)
    }

    fn nav_value(&self, page: Page) -> String {
        let Some(s) = &self.data.summary else {
            return String::new();
        };
        match page {
            Page::Overview | Page::Settings => String::new(),
            Page::Processes => s.processes.map(|n| n.to_string()).unwrap_or_default(),
            Page::Cpu => format!("{:.0}%", s.cpu),
            Page::Memory => format!("{:.0}%", s.mem_percent()),
            Page::Gpu => s
                .gpu
                .as_ref()
                .map_or(DASH.to_owned(), |g| format!("{:.0}%", g.load)),
            Page::Disks => match (s.disk_read, s.disk_write) {
                (Some(r), Some(w)) => format::rate(r + w),
                _ => String::new(),
            },
            Page::Network => s.net_down.map(format::rate).unwrap_or_default(),
            Page::Sensors => s.cpu_temp.map(|t| format!("{t:.0} °C")).unwrap_or_default(),
        }
    }

    fn sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icons = narrow(window);
        let items = Page::ALL.map(|page| self.nav_item(page, icons, cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(sidebar_width(window)))
            .bg(hsla(SURFACE))
            .px(px(10.))
            .py(px(12.))
            .gap(px(2.))
            .border_r_1()
            .border_color(hsla(LINE_SOFT))
            .children(items.into_iter().enumerate().map(|(i, item)| {
                div()
                    .when(i == 2, |d| {
                        d.child(div().mx(px(10.)).my(px(12.)).h(px(1.)).bg(hsla(LINE)))
                    })
                    .child(item)
            }))
            .child(div().flex_1())
            .child(self.nav_item(Page::Settings, icons, cx))
            .child(div().h(px(10.)))
            .child(self.collector_status(icons))
    }

    fn nav_item(
        &self,
        page: Page,
        icons: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let active = page == self.page;
        let item = div()
            .id(page.label())
            .role(gpui::Role::Tab)
            .aria_label(page.label())
            .aria_selected(active)
            .debug_selector(|| format!("nav {}", page.label()))
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(40.))
            .px(px(10.))
            .rounded(CONTROL_RADIUS)
            .cursor_pointer()
            .text_size(px(14.))
            .map(|d| {
                if active {
                    d.bg(alpha(accent(), 0.15))
                        .text_color(hsla(TEXT))
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    d.text_color(hsla(TEXT_2))
                        .hover(|s| s.bg(hsla(SURFACE_2)).text_color(hsla(TEXT)))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
            .child(
                Icon::new(page.icon())
                    .with_size(px(17.))
                    .text_color(hsla(match page {
                        Page::Cpu => accent(),
                        Page::Gpu => ACCENT_GPU,
                        Page::Memory => ACCENT_MEMORY,
                        Page::Disks => ACCENT_DISK,
                        Page::Network => ACCENT_NETWORK,
                        Page::Sensors => WARM,
                        _ if active => link(),
                        _ => MUTED,
                    })),
            );
        if icons {
            let tip: SharedString = match self.nav_value(page) {
                v if v.is_empty() => page.label().into(),
                v => format!("{} · {v}", page.label()).into(),
            };
            return item
                .justify_center()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
        }
        item.child(div().flex_1().child(page.label())).child(
            div()
                .text_size(px(12.))
                .text_color(hsla(MUTED))
                .font_weight(FontWeight::NORMAL)
                .child(self.nav_value(page)),
        )
    }

    fn collector_status(&self, icons: bool) -> impl IntoElement {
        let (dot, title, detail) = match (&self.data.status, &self.data.summary) {
            (Status::Running, Some(s)) => (
                OK,
                "Collector running".to_owned(),
                format!(
                    "{:.1}% CPU · {}",
                    s.collector_cpu,
                    format::bytes(s.collector_rss)
                ),
            ),
            (Status::Unavailable(why), _) => (
                DANGER_TEXT,
                format!("Collector {why}"),
                "systemctl --user start kounter-collector".to_owned(),
            ),
            _ => (MUTED, "Connecting…".to_owned(), String::new()),
        };
        if icons {
            let tip: SharedString = match detail.is_empty() {
                true => title.into(),
                false => format!("{title}\n{detail}").into(),
            };
            return div()
                .id("collector status")
                .h(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(div().size(px(8.)).rounded_full().bg(hsla(dot)));
        }
        div()
            .id("collector status")
            .flex()
            .flex_col()
            .gap(px(3.))
            .px(px(12.))
            .py(px(10.))
            .border_t_1()
            .border_color(hsla(LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().size(px(7.)).rounded_full().bg(hsla(dot)))
                    .child(title),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    div()
                        .pl(px(15.))
                        .text_size(px(11.))
                        .text_color(hsla(MUTED))
                        .child(detail),
                )
            })
    }

    /// The control that picks how far back the graphs reach.
    fn range_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let options = Range::ALL.map(|r| {
            let active = r == self.range;
            div()
                .id(r.label())
                .role(gpui::Role::RadioButton)
                .aria_label(r.label())
                .aria_toggled(active.into())
                .debug_selector(|| format!("range {}", r.label()))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .map(|d| {
                    if active {
                        d.bg(alpha(accent(), 0.16)).text_color(hsla(link()))
                    } else {
                        d.text_color(hsla(MUTED))
                            .hover(|s| s.text_color(hsla(TEXT)))
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.range = r;
                    cx.notify();
                }))
                .child(r.label())
        });
        div()
            .flex()
            .flex_none()
            .p(px(2.))
            .bg(hsla(BG))
            .border_1()
            .border_color(hsla(LINE))
            .rounded(CONTROL_RADIUS)
            .children(options)
    }

    /// How many samples the chosen range holds.
    fn range_slots(&self) -> usize {
        self.data.samples(self.range.seconds())
    }

    /// The busiest processes the page asked for, in a card, with `by` drawn as a bar.
    fn top_processes(
        &self,
        title: &'static str,
        by: Column,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self
            .data
            .summary
            .as_ref()
            .and_then(|s| s.processes)
            .map(|n| format!("View all {n}"))
            .unwrap_or_else(|| "View all".to_owned());
        let gpu = self.data.summary.as_ref().is_some_and(|s| s.gpu.is_some());
        let columns: Vec<Column> = Column::ALL
            .into_iter()
            .filter(|&c| c != Column::Gpu || gpu)
            .collect();
        let header = div()
            .flex()
            .items_center()
            .h(px(32.))
            .bg(alpha(BG, 0.4))
            .border_b_1()
            .border_color(hsla(LINE_SOFT))
            .text_size(px(12.))
            .text_color(hsla(MUTED))
            .font_weight(FontWeight::MEDIUM)
            .children(columns.iter().map(|&c| {
                c.cell(c == by)
                    .child(c.label())
                    .when(c == by, |d| d.text_color(hsla(TEXT)))
            }));
        let rows = if self.page == Page::Overview {
            TOP_ROWS
        } else {
            PAGE_ROWS
        };
        let list: Vec<&ProcessInfo> = self
            .data
            .processes
            .iter()
            .filter(|p| by != Column::Gpu || p.gpu >= 0.0)
            .take(rows as usize)
            .collect();
        let peak = list.iter().map(|p| by.value(p)).fold(by.floor(), f64::max);
        let rows = list.iter().enumerate().map(|(i, p)| {
            div()
                .flex()
                .items_center()
                .h(px(38.))
                .when(i + 1 < list.len(), |r| {
                    r.border_b_1().border_color(hsla(LINE_SOFT))
                })
                .text_size(px(13.))
                .children(columns.iter().map(|&c| {
                    let cell = c.cell(c == by);
                    match c {
                        Column::Name => cell
                            .font_features(kit::words())
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(p.name.clone()),
                        Column::Pid => cell.text_color(hsla(MUTED)).child(p.pid.to_string()),
                        _ if c == by => cell.child(bar(c.value(p), peak, c.color(), c.text(p))),
                        _ => cell.text_color(hsla(TEXT_2)).child(c.text(p)),
                    }
                }))
        });
        let empty = list.is_empty().then(|| {
            kit::empty(if self.data.summary.is_none() {
                "Waiting for the collector…"
            } else if by == Column::Gpu {
                "No process has the GPU open."
            } else {
                "No processes."
            })
        });
        card()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("all-processes {title}")))
                            .role(gpui::Role::Button)
                            .aria_label("Show all processes")
                            .debug_selector(|| "all processes".to_owned())
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(13.))
                            .text_color(hsla(link()))
                            .cursor_pointer()
                            .hover(|s| s.text_color(gpui::rgb(0xCDEEFF)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go(Page::Processes, window, cx)
                            }))
                            .child(count)
                            .child(Icon::new(IconName::ChevronRight).with_size(px(14.))),
                    ),
            )
            .child(header)
            .children(rows)
            .children(empty)
            .child(div().h(px(4.)))
    }
}

/// A column of the small process tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Pid,
    Cpu,
    Memory,
    Gpu,
    Disk,
}

impl Column {
    const ALL: [Column; 6] = [
        Column::Name,
        Column::Pid,
        Column::Cpu,
        Column::Memory,
        Column::Gpu,
        Column::Disk,
    ];

    fn label(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Pid => "PID",
            Column::Cpu => "CPU",
            Column::Memory => "Memory",
            Column::Gpu => "GPU",
            Column::Disk => "Disk",
        }
    }

    /// A cell of this column; the one drawn as a bar is wider.
    fn cell(self, wide: bool) -> Div {
        let d = div()
            .px(px(12.))
            .min_w_0()
            .flex_none()
            .when(self != Column::Name, |d| d.text_right());
        match self {
            Column::Name => d.flex_1().flex_basis(px(0.)).pl(px(16.)),
            _ if wide => d.w(px(240.)),
            Column::Pid => d.w(px(84.)),
            Column::Cpu => d.w(px(80.)),
            Column::Memory => d.w(px(100.)),
            Column::Gpu => d.w(px(70.)),
            Column::Disk => d.w(px(120.)).pr(px(16.)),
        }
    }

    fn value(self, p: &ProcessInfo) -> f64 {
        match self {
            Column::Cpu => p.cpu,
            Column::Memory => p.memory as f64,
            Column::Gpu => p.gpu,
            Column::Disk => p.disk,
            Column::Name | Column::Pid => 0.0,
        }
    }

    /// The least a full bar stands for, so an idle machine's 0.1% doesn't fill one.
    fn floor(self) -> f64 {
        match self {
            Column::Cpu | Column::Gpu => 10.0,
            Column::Disk => 1e6,
            Column::Memory | Column::Name | Column::Pid => 0.0,
        }
    }

    fn text(self, p: &ProcessInfo) -> String {
        match self {
            Column::Name => p.name.clone(),
            Column::Pid => p.pid.to_string(),
            Column::Cpu => format::percent(p.cpu),
            Column::Memory => format::bytes(p.memory),
            Column::Gpu if p.gpu < 0.0 => DASH.to_owned(),
            Column::Gpu => format!("{:.0}%", p.gpu),
            Column::Disk if p.disk <= 0.0 => DASH.to_owned(),
            Column::Disk => format::rate(p.disk),
        }
    }

    fn color(self) -> u32 {
        match self {
            Column::Memory => ACCENT_MEMORY,
            Column::Gpu => ACCENT_GPU,
            Column::Disk => ACCENT_DISK,
            _ => accent(),
        }
    }
}

/// A bar and its value, the bar scaled to the largest value in the table (or its floor).
fn bar(value: f64, peak: f64, color: u32, text: String) -> impl IntoElement {
    let frac = if peak > 0.0 {
        (value.max(0.0) / peak) as f32
    } else {
        0.0
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(kit::meter(frac, color, 4.).flex_1())
        .child(div().w(px(76.)).flex_none().text_right().child(text))
}

impl Render for Kounter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page: AnyElement = match self.page {
            Page::Overview => self.overview(cx).into_any_element(),
            Page::Processes => self.processes_page(window, cx).into_any_element(),
            Page::Cpu => self.cpu_page(cx).into_any_element(),
            Page::Memory => self.memory_page(cx).into_any_element(),
            Page::Gpu => self.gpu_page(cx).into_any_element(),
            Page::Disks => self.disks_page(cx).into_any_element(),
            Page::Network => self.network_page(cx).into_any_element(),
            Page::Sensors => self.sensors_page().into_any_element(),
            Page::Settings => self.settings_page(cx).into_any_element(),
        };
        // The Processes screen scrolls its own table; the others scroll as a whole.
        let content = if self.page == Page::Processes {
            div().flex_1().min_w_0().child(page)
        } else {
            div().flex_1().min_w_0().child(
                div()
                    .id(("page", self.page as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .child(page),
            )
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(hsla(BG))
            .text_color(hsla(TEXT))
            .font_family(SANS)
            .font_features(tabular())
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            // Escape reaches the table as its Cancel action; take it first while asking.
            .capture_action(cx.listener(|this, _: &gpui_base::actions::Cancel, _, cx| {
                if this.page == Page::Processes && this.processes_key("escape", cx) {
                    cx.stop_propagation();
                }
            }))
            // Before the table, so it can't take these keys for itself.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.page == Page::Processes
                    && !this.filter_focused(window, cx)
                    && this.processes_key(event.keystroke.key.as_str(), cx)
                {
                    cx.stop_propagation();
                }
            }))
            .child(self.title_bar())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(window, cx))
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::describe;
    use crate::client::tests::error_reply;
    use std::io;

    #[test]
    fn describes_why_the_collector_is_unavailable() {
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
        ] {
            assert_eq!(describe(&error_reply(name)), "not running", "{name}");
        }
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "timed out");
        assert_eq!(describe(&timeout.into()), "not answering");
        let refused = io::Error::new(io::ErrorKind::ConnectionRefused, "refused");
        assert_eq!(describe(&refused.into()), "no session bus");
        assert_eq!(
            describe(&zbus::Error::Address("none".into())),
            "no session bus"
        );
    }
}
