//! The window: title bar, sidebar and the page it selects.

mod preferences;
mod processes;

use crate::client::{self, Data, Processes, Status, Summary, Want};
use crate::format;
use crate::graph::{self, Graph};
use crate::theme::*;
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, ParentElement,
    PathBuilder, PathStyle, Render, SharedString, StatefulInteractiveElement, StrokeOptions,
    Styled, Subscription, Task, WeakEntity, Window, canvas, div, point, px, relative,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::table::{TableDelegate as _, TableEvent, TableState};
use gpui_component::{Icon, IconName, Sizable as _, TitleBar};
use processes::{Pane, ProcessTable, ProcessesState, reselect};

/// The details pane's states, for tests.
pub mod processes_pane {
    pub use super::processes::Pane;
}
use kounter_proto::KounterProxy;
use std::time::Duration;

/// Rows in the Overview's process table.
const TOP_ROWS: u32 = 7;
/// How long to wait for a Tick before asking the collector directly.
const TICK_TIMEOUT: Duration = Duration::from_secs(6);
/// How long to wait before trying again to reach a collector that didn't answer.
const RETRY: Duration = Duration::from_secs(2);
/// How often to look for a new Plasma accent.
const ACCENT_POLL: Duration = Duration::from_secs(2);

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
}

/// The span of the big CPU graph.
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
            cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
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
        let (processes, detail) = match self.page {
            Page::Overview => (Processes::Top(TOP_ROWS), None),
            Page::Processes => (Processes::All, self.table.read(cx).delegate().selected),
            _ => (Processes::None, None),
        };
        Some(Want {
            last_seq: self.data.last_seq(),
            last_tick: self.data.last_tick(),
            processes,
            filter: self.filter.read(cx).value().to_string(),
            detail,
        })
    }

    /// Show `page`.
    pub fn go(&mut self, page: Page, _: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            self.processes.pane = Pane::Buttons;
            self.show_processes(cx);
            cx.notify();
        }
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
        let list = self.data.processes.clone();
        // A filter shows every match, wherever it sits in the tree.
        let filtering = !self.filter.read(cx).value().is_empty();
        self.table.update(cx, |t, cx| {
            t.delegate_mut().opts.expand_all = filtering;
            t.delegate_mut().set_processes(list);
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

    /// Replace the process list and the selected process's details, as a tick would. For
    /// screenshots and tests, which have no collector.
    pub fn show(
        &mut self,
        processes: Vec<kounter_proto::ProcessInfo>,
        detail: Option<client::Detail>,
        cx: &mut Context<Self>,
    ) {
        self.data.status = Status::Running;
        self.data.processes = processes;
        if let Some(d) = detail {
            let pid = d.pid;
            self.data.set_detail(pid, Some(d));
        }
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
    let conn = zbus::Connection::session().await?;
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
    match e {
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.DBus.Error.ServiceUnknown" =>
        {
            "not running".to_owned()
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

// ---------------------------------------------------------------------------------------------
// Small building blocks

fn mono() -> Div {
    div().font_family(MONO)
}

fn card() -> Div {
    div()
        .bg(hsla(SURFACE))
        .border_1()
        .border_color(hsla(LINE))
        .rounded(CARD_RADIUS)
}

fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(hsla(MUTED))
        .child(text.into())
}

fn card_title(title: &'static str, subtitle: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(label(subtitle))
}

const DASH: &str = "—";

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
    .size(px(22.))
    .flex_none()
}

// ---------------------------------------------------------------------------------------------
// Title bar and sidebar

impl Kounter {
    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tick = self
            .data
            .summary
            .as_ref()
            .map(|s| format!(" · {}", format::tick(s.tick_ms)))
            .unwrap_or_default();
        let filter = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w(px(320.))
            .h(px(34.))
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
                        .aria_label("Filter processes"),
                ),
            )
            .child(
                mono()
                    .text_size(px(11.))
                    .text_color(hsla(MUTED))
                    .px(px(5.))
                    .border_1()
                    .border_color(hsla(KBD_LINE))
                    .rounded(px(4.))
                    .child("/"),
            );
        let heading = if self.page == Page::Processes {
            self.processes_heading(cx).into_any_element()
        } else {
            self.brand(&tick).into_any_element()
        };
        TitleBar::new()
            .h(px(54.))
            .pl(px(16.))
            .child(heading)
            .child(filter)
    }

    fn brand(&self, tick: &str) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(logo())
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Kounter"),
            )
            .child(
                mono()
                    .text_size(px(12.))
                    .text_color(hsla(MUTED))
                    .child(format!("{}{tick}", self.hostname)),
            )
    }

    fn nav_value(&self, page: Page) -> String {
        let Some(s) = &self.data.summary else {
            return String::new();
        };
        match page {
            Page::Overview => String::new(),
            Page::Processes => s.processes.map(|n| n.to_string()).unwrap_or_default(),
            Page::Cpu => format!("{:.0}%", s.cpu),
            Page::Memory => format!("{:.0}%", s.mem_percent()),
            Page::Gpu => s
                .gpu
                .as_ref()
                .map_or(DASH.to_owned(), |g| format!("{:.0}%", g.load)),
            Page::Disks => DASH.to_owned(),
            Page::Network => s.net_down.map(format::rate).unwrap_or_default(),
            Page::Sensors => s.cpu_temp.map(|t| format!("{t:.0}°")).unwrap_or_default(),
            Page::Settings => String::new(),
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut items = Vec::with_capacity(Page::ALL.len());
        for page in Page::ALL {
            items.push(self.nav_item(page, cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(224.))
            .px(px(12.))
            .py(px(16.))
            .gap(px(2.))
            .border_r_1()
            .border_color(hsla(LINE_SOFT))
            .children(items)
            .child(div().flex_1())
            .child(self.nav_item(Page::Settings, cx))
            .child(div().h(px(8.)))
            .child(self.collector_status())
    }

    fn nav_item(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let active = page == self.page;
        div()
            .id(page.label())
            .debug_selector(|| format!("nav {}", page.label()))
            .flex()
            .justify_between()
            .items_center()
            .px(px(12.))
            .py(px(9.))
            .rounded(CONTROL_RADIUS)
            .cursor_pointer()
            .text_size(px(14.))
            .map(|d| {
                if active {
                    d.bg(hsla(SURFACE_2))
                        .text_color(gpui::white())
                        .font_weight(FontWeight::SEMIBOLD)
                } else {
                    d.text_color(hsla(TEXT_2)).hover(|s| s.bg(hsla(SURFACE)))
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
            .child(page.label())
            .child(
                mono()
                    .text_size(px(12.))
                    .text_color(hsla(MUTED))
                    .font_weight(FontWeight::NORMAL)
                    .child(self.nav_value(page)),
            )
    }

    fn collector_status(&self) -> impl IntoElement {
        let (dot, title, detail) = match (&self.data.status, &self.data.summary) {
            (Status::Running, Some(s)) => (
                OK,
                "Collector running".to_owned(),
                format!(
                    "{:.1}% CPU · {} · history {}",
                    s.collector_cpu,
                    format::bytes(s.collector_rss),
                    history_span(s.history_seconds)
                ),
            ),
            (Status::Unavailable(why), _) => (
                DANGER_TEXT,
                format!("Collector {why}"),
                "systemctl --user start kounter-collector".to_owned(),
            ),
            _ => (MUTED, "Connecting…".to_owned(), String::new()),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .rounded(px(10.))
            .bg(hsla(SURFACE))
            .border_1()
            .border_color(hsla(LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(div().size(px(8.)).rounded_full().bg(hsla(dot)))
                    .child(title),
            )
            .when(!detail.is_empty(), |d| {
                d.child(
                    mono()
                        .text_size(px(11.))
                        .text_color(hsla(MUTED))
                        .child(detail),
                )
            })
    }
}

fn history_span(seconds: u32) -> String {
    match seconds {
        s if s >= 3600 && s.is_multiple_of(3600) => format!("{} h", s / 3600),
        s if s >= 60 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

// ---------------------------------------------------------------------------------------------
// Overview

/// A summary card: label, side note, a large value with its unit, and a sparkline.
struct Stat {
    label: &'static str,
    note: String,
    value: String,
    unit: String,
    graph: Option<(Graph, Vec<f32>)>,
    /// Samples in the graph's span.
    slots: usize,
    empty: &'static str,
}

impl Stat {
    fn render(self) -> impl IntoElement {
        card()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(14.))
            .px(px(16.))
            .pb(px(10.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(label(self.label))
                    .child(
                        mono()
                            .text_size(px(11.))
                            .text_color(hsla(MUTED))
                            .child(self.note),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        mono()
                            .text_size(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(38.))
                            .child(self.value),
                    )
                    .child(
                        mono()
                            .text_size(px(13.))
                            .text_color(hsla(MUTED))
                            .child(self.unit),
                    ),
            )
            .child(
                div()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .map(|d| match self.graph {
                        Some((graph, values)) => d.child(graph.render(values, self.slots)),
                        None => d.child(label(self.empty)),
                    }),
            )
    }
}

impl Kounter {
    fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.data;
        let s = d.summary.as_ref();
        let spark = d.samples(60);
        let cpu = Stat {
            label: "CPU",
            note: s
                .and_then(|s| s.freq_max_mhz)
                .map(format::ghz)
                .unwrap_or_default(),
            value: s.map_or(DASH.to_owned(), |s| format!("{:.0}", s.cpu)),
            unit: "%".to_owned(),
            graph: Some((Graph::new(hsla(accent())).fill(0.12), d.cpu.last(spark))),
            slots: spark,
            empty: "",
        };
        let memory = Stat {
            label: "Memory",
            note: s
                .map(|s| format!("swap {}", format::bytes(s.swap_used)))
                .unwrap_or_default(),
            value: s.map_or(DASH.to_owned(), |s| {
                format!("{:.1}", s.mem_used as f64 / (1u64 << 30) as f64)
            }),
            unit: s
                .map(|s| format!("/ {}", format::bytes(s.mem_total)))
                .unwrap_or_default(),
            graph: Some((Graph::new(hsla(TEXT_2)).fill(0.12), d.mem.last(spark))),
            slots: spark,
            empty: "",
        };
        let g = s.and_then(|s| s.gpu.as_ref());
        let gpu = Stat {
            label: "GPU",
            note: g
                .and_then(|g| g.temp)
                .map(|t| format!("{t:.0} °C"))
                .unwrap_or_default(),
            value: g.map_or(DASH.to_owned(), |g| format!("{:.0}", g.load)),
            unit: if g.is_some() {
                "%".to_owned()
            } else {
                String::new()
            },
            graph: g.map(|_| (Graph::new(hsla(ACCENT_GPU)).fill(0.12), d.gpu.last(spark))),
            slots: spark,
            empty: if s.is_some() {
                "No GPU the collector can read"
            } else {
                ""
            },
        };
        let (down, down_unit) = s
            .and_then(|s| s.net_down)
            .map_or((DASH.to_owned(), ""), format::rate_parts);
        let network = Stat {
            label: "Network",
            note: s
                .and_then(|s| s.net_up)
                .map(|up| format!("↑ {}", format::rate(up)))
                .unwrap_or_default(),
            value: down,
            unit: if down_unit.is_empty() {
                String::new()
            } else {
                format!("{down_unit} ↓")
            },
            graph: Some((
                Graph::new(hsla(LINK)).fill(0.12).auto_scale(16_000.0),
                d.net_down.last(spark),
            )),
            slots: spark,
            empty: "",
        };

        div()
            .flex()
            .flex_col()
            .gap(GAP)
            .p(PAGE_PADDING)
            .child(
                div()
                    .flex()
                    .gap(GAP)
                    .child(cpu.render())
                    .child(memory.render())
                    .child(gpu.render())
                    .child(network.render()),
            )
            .child(
                div()
                    .flex()
                    .gap(GAP)
                    .child(self.cpu_card(cx))
                    .child(gpu_card(s.and_then(|s| s.gpu.as_ref()), &d.gpu, spark)),
            )
            .child(self.top_processes(cx))
    }

    fn cpu_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.data.summary.as_ref();
        let subtitle = s.map(cpu_subtitle).unwrap_or_default();
        let range = Range::ALL.map(|r| {
            let active = r == self.range;
            div()
                .id(r.label())
                .debug_selector(|| format!("range {}", r.label()))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .map(|d| {
                    if active {
                        d.bg(hsla(TRACK)).text_color(hsla(TEXT))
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
        let slots = self.data.samples(self.range.seconds());
        card()
            .flex_grow(2.)
            .flex_shrink(1.)
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(card_title("CPU", subtitle))
                    .child(
                        div()
                            .flex()
                            .p(px(2.))
                            .bg(hsla(BG))
                            .border_1()
                            .border_color(hsla(LINE))
                            .rounded(CONTROL_RADIUS)
                            .children(range),
                    ),
            )
            .child(
                div()
                    .relative()
                    .h(px(170.))
                    .child(
                        Graph::new(hsla(accent()))
                            .line_width(2.0)
                            .fill(0.10)
                            .grid(hsla(GRID))
                            .render(self.data.cpu.last(slots), slots),
                    )
                    .child(axis_label("100%").top_0())
                    .child(axis_label("0").bottom_0()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("Per thread"))
                    .child(heat_grid(&self.data.threads)),
            )
    }

    fn top_processes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self
            .data
            .summary
            .as_ref()
            .and_then(|s| s.processes)
            .map(|n| format!("All {n} →"))
            .unwrap_or_else(|| "All →".to_owned());
        let header = row()
            .border_b_1()
            .border_color(hsla(LINE))
            .text_size(px(12.))
            .text_color(hsla(MUTED))
            .font_weight(FontWeight::MEDIUM)
            .children(
                ["Name", "PID", "CPU", "Memory", "GPU", "Disk"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, h)| cell(i).child(h)),
            );
        let top = &self.data.processes[..self.data.processes.len().min(TOP_ROWS as usize)];
        let rows =
            top.iter().enumerate().map(|(i, p)| {
                let last = i + 1 == top.len();
                row()
                    .when(!last, |r| r.border_b_1().border_color(hsla(LINE_SOFT)))
                    .text_size(px(13.))
                    .child(
                        cell(0)
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(p.name.clone()),
                    )
                    .child(
                        cell(1)
                            .font_family(MONO)
                            .text_color(hsla(MUTED))
                            .child(p.pid.to_string()),
                    )
                    .child(cell(2).child(cpu_bar(p.cpu)))
                    .child(cell(3).font_family(MONO).child(format::bytes(p.memory)))
                    .child(cell(4).font_family(MONO).child(if p.gpu < 0.0 {
                        DASH.to_owned()
                    } else {
                        format!("{:.0}%", p.gpu)
                    }))
                    .child(cell(5).font_family(MONO).text_color(hsla(MUTED)).child(
                        if p.disk < 0.0 {
                            DASH.to_owned()
                        } else {
                            format::rate(p.disk)
                        },
                    ))
            });
        card()
            .pt(px(4.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .px(px(16.))
                    .py(px(12.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Top processes"),
                    )
                    .child(
                        div()
                            .id("all-processes")
                            .text_size(px(13.))
                            .text_color(hsla(link()))
                            .cursor_pointer()
                            .hover(|s| s.text_color(gpui::rgb(0xCDEEFF)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go(Page::Processes, window, cx)
                            }))
                            .child(count),
                    ),
            )
            .child(header)
            .children(rows)
            .when(top.is_empty(), |d| {
                d.child(div().px(px(16.)).py(px(14.)).child(label(
                    if self.data.summary.is_some() {
                        "No matching processes"
                    } else {
                        "Waiting for the collector…"
                    },
                )))
            })
    }
}

fn cpu_subtitle(s: &Summary) -> String {
    let mut parts = Vec::with_capacity(4);
    if let Some(model) = &s.cpu_model {
        parts.push(format::cpu_model(model));
    }
    match s.cpu_cores {
        Some(cores) => parts.push(format!("{cores} cores / {} threads", s.cpu_threads)),
        None => parts.push(format!("{} threads", s.cpu_threads)),
    }
    if let Some(f) = s.freq_max_mhz {
        parts.push(format::ghz(f));
    }
    if let Some(t) = s.cpu_temp {
        parts.push(format!("{t:.0} °C"));
    }
    parts.join(" · ")
}

fn axis_label(text: &'static str) -> Div {
    mono()
        .absolute()
        .right_0()
        .text_size(px(10.))
        .text_color(hsla(MUTED))
        .child(text)
}

/// One tile per hardware thread, shaded by load.
fn heat_grid(loads: &[f64]) -> impl IntoElement {
    let n = loads.len();
    let columns = match n {
        0..=12 => n.max(1),
        13..=32 => n.div_ceil(2),
        _ => 16,
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(loads.chunks(columns).map(|chunk| {
            div()
                .flex()
                .gap(px(4.))
                .children(chunk.iter().map(|&load| {
                    let a = 0.10 + (load / 100.0).clamp(0.0, 1.0) as f32 * 0.85;
                    mono()
                        .flex_1()
                        .h(px(30.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(alpha(accent(), a))
                        .text_color(hsla(if a > 0.55 { BG } else { TEXT }))
                        .child(format!("{load:.0}"))
                }))
                // Keep a short last row's tiles the same width as the others.
                .children((chunk.len()..columns).map(|_| div().flex_1()))
        }))
}

fn gpu_card(g: Option<&client::Gpu>, history: &client::Series, slots: usize) -> impl IntoElement {
    let card = card()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(0.))
        .min_w(px(280.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .p(px(16.));
    let Some(g) = g else {
        return card.child(card_title("GPU", "Not available")).child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(label(
                    "No GPU the collector can read (NVIDIA cards only, for now)",
                )),
        );
    };
    let vram = match (g.mem_used, g.mem_total) {
        (Some(used), Some(total)) if total > 0 => Some((used, total)),
        _ => None,
    };
    let row = |name: &'static str, value: String| {
        div()
            .flex()
            .justify_between()
            .text_size(px(13.))
            .child(div().text_color(hsla(MUTED)).child(name))
            .child(mono().child(value))
    };
    let tile = |name: &'static str, value: Option<String>| {
        div()
            .bg(hsla(BG))
            .border_1()
            .border_color(hsla(INSET_LINE))
            .rounded(CONTROL_RADIUS)
            .px(px(12.))
            .py(px(10.))
            .min_w_0()
            .flex_1()
            .child(label(name).text_size(px(11.)))
            .child(
                mono()
                    .mt(px(2.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(value.unwrap_or_else(|| DASH.to_owned())),
            )
    };
    let power = g.power.map(|p| match g.power_limit {
        Some(limit) => format!("{p:.0} / {limit:.0} W"),
        None => format!("{p:.0} W"),
    });
    card.child(card_title(
        "GPU",
        format!("{} · {}", format::gpu_model(&g.name), g.source),
    ))
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(18.))
            .child(
                div()
                    .relative()
                    .size(px(104.))
                    .flex_none()
                    .child(graph::ring(
                        (g.load / 100.0) as f32,
                        9.0,
                        hsla(ACCENT_GPU),
                        hsla(TRACK),
                    ))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .child(
                                mono()
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{:.0}%", g.load)),
                            )
                            .child(label("load").text_size(px(11.))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child(row(
                        "VRAM",
                        vram.map_or(DASH.to_owned(), |(used, total)| {
                            format!("{} / {}", format::gib(used), format::bytes(total))
                        }),
                    ))
                    .child(
                        div().h(px(6.)).rounded(px(3.)).bg(hsla(TRACK)).child(
                            div()
                                .h_full()
                                .rounded(px(3.))
                                .bg(hsla(ACCENT_GPU))
                                .w(relative(vram.map_or(0.0, |(used, total)| {
                                    (used as f64 / total as f64).clamp(0.0, 1.0) as f32
                                }))),
                        ),
                    )
                    .child(row(
                        "Encoder",
                        g.encoder.map_or(DASH.to_owned(), |e| format!("{e:.0}%")),
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(tile("Temperature", g.temp.map(|t| format!("{t:.0} °C"))))
                    .child(tile("Power", power)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(tile(
                        "Core clock",
                        g.clock_mhz.map(|c| format!("{c:.0} MHz")),
                    ))
                    .child(tile("Fan", g.fan.map(|f| format!("{f:.0}%")))),
            ),
    )
    .child(
        div()
            .h(px(40.))
            .child(Graph::new(hsla(ACCENT_GPU)).render(history.last(slots), slots)),
    )
}

/// A process-table row; cells take their widths from [`cell`].
fn row() -> Div {
    div().flex().items_center()
}

fn cell(column: usize) -> Div {
    let d = div().px(px(12.)).py(px(10.)).min_w_0();
    match column {
        0 => d.w(relative(0.22)).pl(px(16.)),
        1 => d.w(relative(0.10)),
        2 => d.w(relative(0.30)),
        3 => d.w(relative(0.13)),
        4 => d.w(relative(0.09)),
        _ => d.flex_1(),
    }
}

/// A bar and a value. The bar is full at 25% of the whole machine, so ordinary loads show.
fn cpu_bar(cpu: f64) -> impl IntoElement {
    let frac = (cpu / 25.0).clamp(0.0, 1.0) as f32;
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .h(px(4.))
                .rounded(px(2.))
                .bg(hsla(TRACK))
                .child(
                    div()
                        .h_full()
                        .w(relative(frac))
                        .rounded(px(2.))
                        .bg(hsla(accent())),
                ),
        )
        .child(
            mono()
                .w(px(48.))
                .flex_none()
                .text_right()
                .child(format::percent(cpu)),
        )
}

fn placeholder(page: Page) -> impl IntoElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(page.label()),
        )
        .child(label("This page isn't built yet."))
}

impl Render for Kounter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page: AnyElement = match self.page {
            Page::Overview => self.overview(cx).into_any_element(),
            Page::Processes => self.processes_page(cx).into_any_element(),
            Page::Settings => self.settings_page(cx).into_any_element(),
            other => placeholder(other).into_any_element(),
        };
        // The Processes screen takes the whole window, as mocked; its back arrow leads out.
        let body = if self.page == Page::Processes {
            div().flex_1().min_h_0().child(page)
        } else {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.sidebar(cx))
                .child(
                    div()
                        .id("page")
                        .flex_1()
                        .min_w_0()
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
            .child(self.title_bar(cx))
            .child(body)
    }
}
