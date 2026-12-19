//! The window, page navigation and collector feed.

mod cpu;
mod devices;
mod kit;
mod memory;
mod overview;
mod preferences;
mod processes;
mod ranking;

use crate::client::{self, Data, Processes, Status, Want};
use crate::procs::{Sort, View};
use crate::theme::*;
use futures_util::future::{Either, select};
use futures_util::{FutureExt as _, StreamExt as _};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, ParentElement,
    PathBuilder, PathStyle, Render, SharedString, StatefulInteractiveElement, StrokeOptions,
    Styled, Subscription, Task, WeakEntity, Window, WindowBounds, canvas, div, point, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::table::{TableDelegate as _, TableEvent, TableState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, IconName, Sizable as _, TitleBar};
use gpui_kit_assets::IconName as Lucide;
use kit::tabular;
use kounter_proto::{KounterProxy, ProcessInfo};
use processes::{ProcessTable, ProcessesState, reselect};
use ranking::Rank;
use std::time::Duration;

/// The details pane's states, for tests.
pub mod processes_pane {
    pub use super::processes::Pane;
}

const TOP_ROWS: u32 = 16;
const SIDE_BY_SIDE: f32 = 940.;
/// The shadow on a floating window occupies part of the viewport.
fn content_width(window: &Window) -> gpui::Pixels {
    let pad = gpui_component::window_paddings(window);
    window.viewport_size().width - pad.left - pad.right
}

/// How long to wait for a Tick before asking the collector directly.
const TICK_TIMEOUT: Duration = Duration::from_secs(6);
/// How long to wait before trying again to reach a collector that didn't answer.
const RETRY: Duration = Duration::from_secs(2);
/// How long a call to the collector may take: past it, the collector counts as not answering.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a window size must hold before it is saved.
const SIZE_SETTLES: Duration = Duration::from_secs(1);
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

    /// The name app.conf keeps it by. Settings isn't one to come back to.
    fn key(self) -> Option<String> {
        (self != Page::Settings).then(|| self.label().to_lowercase())
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.key().as_deref() == Some(key))
    }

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
    rank: Rank,
    ranking_open: bool,
    sensor_kind: Option<&'static str>,
    inspected: Option<u32>,
    history: overview::HistoryView,
    filter: Entity<InputState>,
    focus: FocusHandle,
    hostname: SharedString,
    uid: u32,
    table: Entity<TableState<ProcessTable>>,
    processes: ProcessesState,
    list_paused: bool,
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
    feed: Option<Task<()>>,
    _set_tick: Option<Task<()>>,
    _accent: Option<Task<()>>,
    _save_size: Option<Task<()>>,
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
        this.settings = crate::settings::Settings::load();
        this.persist = true;
        this.restore_place(window, cx);
        this.follow(cx);
        this._subscriptions.push(cx.observe_window_visibility(
            window,
            |this, visibility, _, cx| {
                if visibility.is_visible() {
                    if this.feed.is_none() {
                        this.follow(cx);
                        cx.notify();
                    }
                } else {
                    // Dropping the tasks also releases the Tick subscription, retry
                    // timer and accent poll. Activation uses a separate connection.
                    this.feed = None;
                    this._accent = None;
                    this._page = None;
                    this._detail = None;
                    this.proxy = None;
                    this.data.filesystems = None;
                }
            },
        ));
        this
    }

    /// Subscribe while visible. The first fetch also catches up after a gap.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.feed = Some(cx.spawn(async move |this, cx| run_feed(this, cx).await));
        self.check_system_accent(cx);
        self.apply_accent(cx);
        // Notice a new Plasma accent: kdeglobals is small, but only re-read when it changes.
        self._accent = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ACCENT_POLL).await;
                let gone = this
                    .update(cx, |t, cx| {
                        if t.check_system_accent(cx) {
                            t.apply_accent(cx);
                        }
                    })
                    .is_err();
                if gone {
                    return;
                }
            }
        }));
    }

    /// A view showing fixed `data`, for screenshots and tests.
    pub fn with_data(data: Data, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Name, command or PID…"));
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        let table = cx.new(|cx| {
            TableState::new(ProcessTable::new(uid), window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
        });
        let subscriptions = vec![
            cx.subscribe(&table, |this, table, event: &TableEvent, cx| {
                if let TableEvent::SelectRow(ix) = event {
                    let pid = table.read(cx).delegate().pid_at(*ix);
                    if pid.is_some() && pid != table.read(cx).delegate().selected {
                        table.update(cx, |t, _| t.delegate_mut().selected = pid);
                        this.processes.pending = None;
                        this.processes.copied = None;
                        this.refresh_detail(cx);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                // The collector filters: fetch the list for the new filter now.
                if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                    cx.notify();
                }
                if matches!(event, InputEvent::Change) {
                    this.list_paused = false;
                    if this.page == Page::Processes && this.selected_process(cx).is_some() {
                        this.close_details(cx);
                    }
                    this.refresh(cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            data,
            page: Page::Overview,
            range: Range::Minute,
            rank: Rank::Cpu,
            ranking_open: false,
            sensor_kind: None,
            inspected: None,
            history: overview::HistoryView::default(),
            filter,
            focus,
            hostname: hostname().into(),
            uid,
            table,
            processes: ProcessesState::new(),
            list_paused: false,
            proxy: None,
            settings: crate::settings::Settings::default(),
            persist: false,
            system_accent: None,
            kdeglobals_seen: None,
            pending_tick: None,
            _page: None,
            _detail: None,
            feed: None,
            _set_tick: None,
            _accent: None,
            _save_size: None,
            _subscriptions: subscriptions,
        }
    }

    /// Save the settings, unless this view is a test's or a screenshot's.
    fn save_settings(&self) {
        if self.persist
            && let Err(e) = self.settings.save()
        {
            eprintln!("kounter: could not save the settings: {e}");
        }
    }

    /// Come back to the page, process view and sort the window was left on, and keep them
    /// (and the window's size) as they change.
    fn restore_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.page.as_deref().and_then(Page::from_key) {
            self.page = page;
            self.rank = Rank::for_page(page);
        }
        let view = self.settings.view.as_deref().and_then(View::from_key);
        let sort = self.settings.sort.as_deref().and_then(Sort::from_key);
        self.table.update(cx, |t, _| {
            let opts = &mut t.delegate_mut().opts;
            opts.view = view.unwrap_or(opts.view);
            opts.sort = sort.unwrap_or(opts.sort);
        });
        self._subscriptions
            .push(cx.observe(&self.table, |this, table, cx| {
                let opts = &table.read(cx).delegate().opts;
                let (view, sort) = (Some(opts.view.key().to_owned()), Some(opts.sort.key()));
                if this.settings.view != view || this.settings.sort != sort {
                    this.settings.view = view;
                    this.settings.sort = sort;
                    this.save_settings();
                }
            }));
        // Resizing sends a stream of sizes: keep the one it stops at.
        self._subscriptions
            .push(cx.observe_window_bounds(window, |this, window, cx| {
                let size = match window.window_bounds() {
                    WindowBounds::Windowed(b) | WindowBounds::Maximized(b) => b.size,
                    WindowBounds::Fullscreen(_) => return,
                };
                let size = Some((f32::from(size.width), f32::from(size.height)));
                this._save_size = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SIZE_SETTLES).await;
                    let _ = this.update(cx, |t, _| {
                        if t.settings.window != size {
                            t.settings.window = size;
                            t.save_settings();
                        }
                    });
                }));
            }));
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

    fn want(&self, cx: &App) -> Want {
        let mut want = Want {
            last_collector: self.data.last_collector(),
            last_seq: self.data.last_seq(),
            last_tick: self.data.last_tick(),
            // Cheap, and read on every page so each disk's and interface's graph is already
            // drawn when its page opens.
            disks: true,
            interfaces: true,
            // Mount usage has no graph. Fetch it on entry and each tick on Disks.
            filesystems: self.page == Page::Disks,
            ..Want::default()
        };
        match self.page {
            Page::Overview | Page::Cpu | Page::Memory | Page::Gpu | Page::Disks => {
                want.processes = Processes::Top(TOP_ROWS, self.rank.key());
                want.detail = self.inspected;
                want.thread_history = self.page == Page::Cpu;
                want.thread_history_full = self.data.thread_history_full;
            }
            Page::Processes => {
                want.processes = Processes::All;
                want.filter = self.filter.read(cx).value().to_string();
                want.detail = self.table.read(cx).delegate().selected;
            }
            Page::Network => {}
            Page::Sensors => want.sensors = true,
            Page::Settings => {}
        }
        want
    }

    /// Show `page`.
    pub fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page && self.ranking_open {
            self.ranking_open = false;
            if self.inspected.is_some() {
                self.close_details(cx);
            }
            cx.notify();
        }
        if self.page != page {
            self.page = page;
            self.list_paused = false;
            self.ranking_open = false;
            self.history = overview::HistoryView::default();
            self.inspected = None;
            self._detail = None;
            self.rank = Rank::for_page(page);
            if let Some(key) = page.key() {
                self.settings.page = Some(key);
                self.save_settings();
            }
            // Drop keyboard focus from the old page, especially its process filter.
            self.focus.focus(window, cx);
            self.processes.pending = None;
            // Another page's list would show for a tick.
            self.data.processes.clear();
            if page == Page::Disks {
                self.data.filesystems = None;
            }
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
        let want = self.want(cx);
        let page = self.page;
        let rank = self.rank;
        self._page = Some(cx.spawn(async move |this, cx| {
            let fetch = cx
                .background_executor()
                .spawn(async move { client::fetch_page(proxy, want).await });
            if let Ok(update) = fetch.await {
                let _ = this.update(cx, |t, cx| {
                    if t.page == page && t.rank == rank {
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
        let was_running = self.data.status == Status::Running;
        let has_processes = update.has_processes();
        let restarted = self.data.apply(update);
        if restarted {
            self.list_paused = false;
            self.history = overview::HistoryView::default();
            // Discard any pending replies from the previous collector.
            self._page = None;
            self._detail = None;
        }
        if has_processes {
            if self.page == Page::Overview {
                self.history.record(&self.data);
            }
            self.show_processes(cx);
        }
        if self.pending_tick.is_some() && self.pending_tick == self.data.last_tick() {
            self.pending_tick = None;
        }
        // A frozen plot with a recorded ranking has no live pixels. Still apply
        // every tick for resume, the comparison with now and collector recovery.
        if !was_running || self.history.recording().is_none() {
            cx.notify();
        }
    }

    /// Hand the latest list to the process table.
    fn show_processes(&mut self, cx: &mut Context<Self>) {
        self.check_confirmation(cx);
        if self.page != Page::Processes || self.list_paused || self.data.status != Status::Running {
            return;
        }
        // Fetched before the filter last changed: the list for the new one is on its way.
        if self.data.processes_filter != self.filter_text(cx) {
            return;
        }
        // On Processes the table owns the list. Rankings use the separate
        // top-N query on the other pages.
        let list = std::mem::take(&mut self.data.processes);
        self.table.update(cx, |t, cx| {
            if t.delegate().filter != self.data.processes_filter {
                t.scroll_to_row(0, cx);
            }
            t.delegate_mut()
                .set_processes(list, &self.data.processes_filter);
            reselect(t, cx);
            cx.notify();
        });
    }

    /// Fetch the selected process's details now rather than at the next tick.
    fn refresh_detail(&mut self, cx: &mut Context<Self>) {
        let (Some(proxy), Some(pid)) = (self.proxy.clone(), self.selected_process(cx)) else {
            return;
        };
        self._detail = Some(cx.spawn(async move |this, cx| {
            let fetch = cx
                .background_executor()
                .spawn(async move { client::detail(&proxy, pid).await });
            if let Ok(detail) = fetch.await {
                let _ = this.update(cx, |t, cx| {
                    if t.selected_process(cx) == Some(pid) {
                        t.data.set_detail(pid, detail);
                        t.check_confirmation(cx);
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
        if let Some(pid) = detail
            .as_ref()
            .map(|d| d.pid)
            .or_else(|| self.selected_process(cx))
        {
            self.data.set_detail(pid, detail);
        }
        self.show_processes(cx);
        cx.notify();
    }

    /// Replace everything the view shows, as the feed would. For screenshots.
    pub fn set_data(&mut self, data: Data, cx: &mut Context<Self>) {
        self.data = data;
        if self.page == Page::Overview {
            self.history.record(&self.data);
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
        if self.page == Page::Processes {
            self.table.read(cx).delegate().selected
        } else {
            self.inspected
        }
    }

    fn find_process(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::Processes, window, cx);
        if self.selected_process(cx).is_some() {
            self.close_details(cx);
        }
        self.filter.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // `/` jumps to the filter, unless the filter already has the keyboard.
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.control
            && let Some(page) = key
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| Page::ALL.get(n))
        {
            self.go(*page, window, cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.ranking_open && content_width(window) < px(SIDE_BY_SIDE) {
            self.ranking_open = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.filter_focused(window, cx) {
            return;
        }
        if self.page == Page::Overview
            && (key == "space" || (key == "escape" && self.history.frozen.is_some()))
        {
            self.toggle_history(cx);
            cx.stop_propagation();
        }
        if key == "/" || (event.keystroke.modifiers.control && key == "f") {
            self.find_process(window, cx);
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
        let query = want.processes;
        let mut update = cx
            .background_executor()
            .spawn(client::fetch(proxy.clone(), want))
            .await?;
        let applied = this.update(cx, |t, cx| {
            if t.data.summary.is_none() {
                crate::report("first data");
            }
            // A tick can finish after a page or ranking change. Its samples are
            // still current, but its process rows belong to the old query.
            if t.want(cx).processes != query {
                update.discard_processes();
            }
            t.apply(update, cx);
        });
        if applied.is_err() {
            return Ok(());
        }
        // Ticks that came during a slow fetch are one fetch's worth, not one each: drop them
        // all and fetch again now, or the view falls further behind with every slow fetch.
        let mut missed = false;
        while let Some(tick) = ticks.next().now_or_never() {
            if tick.is_none() {
                return Err(stopped());
            }
            missed = true;
        }
        if missed {
            continue;
        }
        // Wait for the next tick. If none comes, ask anyway: that finds a collector that died.
        let timeout = cx.background_executor().timer(TICK_TIMEOUT);
        if let Either::Left((None, _)) = select(ticks.next(), timeout).await {
            return Err(stopped());
        }
    }
}

fn stopped() -> zbus::Error {
    zbus::Error::Failure("the collector stopped sending ticks".into())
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
// Title bar and navigation

impl Kounter {
    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let brand = div()
            .debug_selector(|| "title content".into())
            .h_full()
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
            .when(content_width(window) >= px(800.), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(hsla(MUTED))
                        .max_w(px(180.))
                        .truncate()
                        .child(self.hostname.clone()),
                )
            });
        let focused = self.filter_focused(window, cx);
        let search_width = px(if content_width(window) >= px(780.) {
            280.
        } else {
            232.
        });
        let shortcut = || {
            div()
                .text_size(px(12.))
                .px(px(5.))
                .rounded(px(4.))
                .bg(hsla(SURFACE_2))
                .text_color(hsla(MUTED))
                .child("/")
        };
        let filter = if self.page == Page::Processes {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .w(search_width)
                .h(px(26.))
                .px(px(10.))
                .mr(px(12.))
                .bg(hsla(BG))
                .border_1()
                .border_color(hsla(if focused { accent() } else { KBD_LINE }))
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
                .when(
                    !focused && self.filter.read(cx).value().is_empty() && search_width > px(240.),
                    |d| d.child(shortcut()),
                )
        } else {
            div().mr(px(12.)).child(
                div()
                    .id("find-process")
                    .debug_selector(|| "find process".to_owned())
                    .role(gpui::Role::Button)
                    .aria_label("Find a process")
                    .h(px(26.))
                    .w(search_width)
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(10.))
                    .rounded(CONTROL_RADIUS)
                    .bg(hsla(BG))
                    .border_1()
                    .border_color(hsla(LINE))
                    .cursor_pointer()
                    .text_color(hsla(MUTED))
                    .text_size(px(13.))
                    .hover(|d| d.border_color(hsla(MUTED)))
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.prevent_default()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.find_process(window, cx);
                    }))
                    .child(Icon::new(IconName::Search).with_size(px(14.)))
                    .child(div().flex_1().child("Find a process"))
                    .child(shortcut()),
            )
        };
        TitleBar::new()
            // GPUI Kit uses 34px buttons. The bottom border takes one pixel.
            .h(px(35.))
            .pl(px(18.))
            .child(brand)
            .child(filter)
    }

    fn navigation(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = content_width(window);
        let small = width < px(780.);
        let tab = |page: Page, cx: &mut Context<Self>| {
            let active = page == self.page;
            div()
                .id(page.label())
                .role(gpui::Role::Tab)
                .aria_label(page.label())
                .aria_selected(active)
                .debug_selector(move || format!("nav {}", page.label()))
                .flex()
                .items_center()
                .justify_center()
                .h(px(32.))
                .gap(px(7.))
                .px(px(if small { 7. } else { 12. }))
                .rounded(CONTROL_RADIUS)
                .when(active, |d| d.bg(alpha(accent(), 0.14)))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(hsla(if active { link() } else { TEXT_2 }))
                .cursor_pointer()
                .hover(|s| s.bg(hsla(SURFACE_2)).text_color(hsla(TEXT)))
                .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
                .when(!small && page != Page::Settings, |d| {
                    d.child(Icon::new(page.icon()).with_size(px(16.)))
                })
                .when(page != Page::Settings, |d| d.child(page.label()))
                .when(page == Page::Settings, |d| {
                    d.child(Icon::new(page.icon()).with_size(px(17.)))
                        .tooltip(|w, cx| Tooltip::new("Settings").build(w, cx))
                })
        };
        let view = cx.entity();
        let hardware = Page::ALL[2..].contains(&self.page);
        let active = self.page;
        div()
            .h(px(48.))
            .gap(px(if small { 1. } else { 4. }))
            .px(px(if small { 4. } else { 10. }))
            .flex_none()
            .flex()
            .items_center()
            .bg(hsla(SURFACE))
            .border_b_1()
            .border_color(hsla(LINE))
            .child(tab(Page::Overview, cx))
            .child(tab(Page::Processes, cx))
            .child(
                div()
                    .rounded(CONTROL_RADIUS)
                    .when(hardware, |d| d.bg(alpha(accent(), 0.14)))
                    .debug_selector(|| "hardware menu".into())
                    .child(
                        Button::new("hardware")
                            .ghost()
                            .when(!small, |b| {
                                b.icon(Icon::new(if hardware {
                                    active.icon()
                                } else {
                                    Lucide::Cpu
                                }))
                            })
                            .label(if hardware { active.label() } else { "Hardware" })
                            .accessibility_label("Hardware")
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, window, _| {
                                for &page in &Page::ALL[2..] {
                                    menu = menu.item(
                                        PopupMenuItem::new(page.label())
                                            .icon(Icon::new(page.icon()))
                                            .checked(active == page)
                                            .on_click(
                                                window
                                                    .listener_for(&view, move |this, _, w, cx| {
                                                        this.go(page, w, cx)
                                                    }),
                                            ),
                                    );
                                }
                                menu
                            }),
                    ),
            )
            .child(div().flex_1())
            .when(self.page == Page::Overview, |d| {
                d.child(self.timeline_controls(small, cx))
            })
            .when(
                self.page == Page::Processes
                    && (self.selected_process(cx).is_none()
                        || content_width(window) >= px(processes::INLINE_INSPECTOR)),
                |d| d.child(self.process_controls(width, cx)),
            )
            .child(tab(Page::Settings, cx))
    }

    fn range_picker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let range = self.range;
        div().debug_selector(|| "time range".into()).child(
            Button::new("range")
                .ghost()
                .label(range.label())
                .dropdown_caret(true)
                .accessibility_label("Time range")
                .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |mut menu, window, _| {
                    for r in Range::ALL {
                        menu =
                            menu.item(PopupMenuItem::new(r.label()).checked(range == r).on_click(
                                window.listener_for(&view, move |this, _, _, cx| {
                                    if this.range != r {
                                        this.range = r;
                                        this.history.cursor = None;
                                        this.history.pinned = None;
                                        cx.notify();
                                    }
                                }),
                            ));
                    }
                    menu
                }),
        )
    }

    /// How many samples the chosen range holds.
    fn range_slots(&self) -> usize {
        self.data.samples(self.range.seconds())
    }
}

impl Render for Kounter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if content_width(window) >= px(SIDE_BY_SIDE) {
            self.ranking_open = false;
        } else if self.inspected.is_some() {
            self.ranking_open = true;
        }
        let has_ranking = matches!(
            self.page,
            Page::Overview | Page::Cpu | Page::Memory | Page::Gpu | Page::Disks
        );
        let narrow = has_ranking && content_width(window) < px(SIDE_BY_SIDE);
        let stale =
            matches!(self.data.status, Status::Unavailable(_)) && self.data.summary.is_some();
        crate::graph::set_newest(self.data.last_seq().unwrap_or(0));
        let content = div().flex().flex_1().min_w_0().min_h_0();
        let content = if narrow && self.ranking_open {
            content.child(self.ranking(window, cx))
        } else {
            let page: AnyElement = match self.page {
                Page::Overview => self.overview(window, cx).into_any_element(),
                Page::Processes => self.processes_page(window, cx).into_any_element(),
                Page::Cpu => self.cpu_page(window, cx).into_any_element(),
                Page::Memory => self.memory_page(window, cx).into_any_element(),
                Page::Gpu => self.gpu_page(window, cx).into_any_element(),
                Page::Disks => self.disks_page(window, cx).into_any_element(),
                Page::Network => self.network_page(window, cx).into_any_element(),
                Page::Sensors => self.sensors_page(window, cx).into_any_element(),
                Page::Settings => self.settings_page(cx).into_any_element(),
            };
            let main = div()
                .id(("page", self.page as usize))
                .flex_1()
                .min_w_0()
                .h_full()
                .when(
                    !matches!(self.page, Page::Overview | Page::Processes),
                    |d| d.overflow_y_scroll(),
                )
                .child(page);
            content.child(main).when(has_ranking && !narrow, |d| {
                d.child(self.ranking(window, cx))
            })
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
                if (this.page == Page::Processes || this.inspected.is_some())
                    && this.processes_key("escape", cx)
                {
                    cx.stop_propagation();
                }
            }))
            // Before the table, so it can't take these keys for itself.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.page == Page::Processes && this.filter_focused(window, cx) {
                    if event.keystroke.key == "f" && event.keystroke.modifiers.control {
                        this.find_process(window, cx);
                        cx.stop_propagation();
                    } else if event.keystroke.key == "escape" {
                        this.filter
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        this.focus.focus(window, cx);
                        cx.stop_propagation();
                    } else if event.keystroke.key == "enter" && this.open_first_match(window, cx) {
                        cx.stop_propagation();
                    }
                    return;
                }
                if (this.page == Page::Processes || this.inspected.is_some())
                    && this.processes_key(event.keystroke.key.as_str(), cx)
                {
                    cx.stop_propagation();
                }
            }))
            .child(self.title_bar(window, cx))
            .child(self.navigation(window, cx))
            // Readings from before the collector went away are dimmed, so nobody takes them
            // for current ones.
            .child(content.when(stale, |d| d.opacity(0.45)))
            .when(narrow, |d| d.child(self.ranking_toggle(cx)))
            .when(self.data.status != Status::Running, |d| {
                let message = match &self.data.status {
                    Status::Unavailable(why) if stale => {
                        format!("Collector {why}: these readings are from before it stopped.")
                    }
                    Status::Unavailable(why) => format!("Collector {why}"),
                    _ => "Connecting…".into(),
                };
                d.child(
                    div()
                        .debug_selector(|| "collector status".into())
                        .flex_none()
                        .px(px(18.))
                        .py(px(6.))
                        .truncate()
                        .text_size(px(13.))
                        .border_t_1()
                        .border_color(hsla(LINE))
                        .bg(hsla(SURFACE))
                        .text_color(hsla(if stale { WARM } else { MUTED }))
                        .child(message),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::describe;
    use crate::client::tests::error_reply;
    use std::io;

    #[cfg(feature = "test-support")]
    #[gpui::test]
    fn a_new_collector_cannot_inherit_graphs_or_recorded_rankings(cx: &mut gpui::TestAppContext) {
        use super::{
            Data, Kounter,
            client::tests::{fetch_graphs, sample_collector},
        };
        cx.update(crate::init);
        let (view, cx) =
            cx.add_window_view(|window, cx| Kounter::with_data(Data::default(), window, cx));
        view.update(cx, |v, cx| {
            // The old collector had a different workload, at the same sampling rate.
            let (_old, proxy) = sample_collector();
            v.apply(fetch_graphs(&proxy, v.want(cx)), cx);
            v.data.cpu = [25., 26.].into_iter().collect();
            v.data.recent.push("temp", 70.);
            v.data.summary.as_mut().unwrap().seq = 120;
            v.history.record(&v.data);
            v.data.summary.as_mut().unwrap().seq = 121;
            v.pin_sample(1);
            assert!(v.history.recording().is_some());

            // Reconnect when the replacement also happens to be at 121.
            let (_new, proxy) = sample_collector();
            v.apply(fetch_graphs(&proxy, v.want(cx)), cx);
            assert_eq!(v.data.cpu.last(5), [10., 20., 81.]);
            assert!(v.data.recent.single("temp").is_none());
            assert!(v.history.frozen.is_none());
            v.pin_sample(1);
            assert!(v.history.recording().is_none());
        });
    }

    #[cfg(feature = "test-support")]
    #[gpui::test]
    fn cpu_page_refills_thread_graphs_on_the_first_tick_after_a_gap(cx: &mut gpui::TestAppContext) {
        use super::{
            Data, Kounter, Page,
            client::tests::{fetch_graphs, sample_collector},
        };
        cx.update(crate::init);
        let (view, cx) =
            cx.add_window_view(|window, cx| Kounter::with_data(Data::default(), window, cx));
        view.update(cx, |v, cx| {
            let (_server, proxy) = sample_collector();
            v.page = Page::Cpu;
            v.apply(fetch_graphs(&proxy, v.want(cx)), cx);
            assert!(v.data.thread_history_full);
            v.data.thread_history[0] = [12., 27.].into_iter().collect();

            // Probing the same tick must not fetch every thread again.
            v.apply(fetch_graphs(&proxy, v.want(cx)), cx);
            assert_eq!(v.data.thread_history[0].last(5), [12., 27.]);

            v.data.summary.as_mut().unwrap().seq = 50;
            v.apply(fetch_graphs(&proxy, v.want(cx)), cx);
            assert_eq!(v.data.thread_history[0].last(5), [10., 20., 81.]);
            assert!(v.data.thread_history_full);
        });
    }

    #[cfg(feature = "test-support")]
    #[gpui::test]
    fn only_redraw_a_paused_overview_for_live_content(cx: &mut gpui::TestAppContext) {
        use super::{Data, Kounter, Status, client};
        use std::{cell::Cell, rc::Rc};

        cx.update(crate::init);
        let (view, cx) =
            cx.add_window_view(|window, cx| Kounter::with_data(Data::default(), window, cx));
        view.update(cx, |v, cx| {
            v.apply(client::Update::default(), cx);
            v.pin_sample(0);
        });
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        let _watch = cx.update(|_, cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
        view.update(cx, |v, cx| v.apply(client::Update::default(), cx));
        assert_eq!(changes.get(), 0);
        view.update(cx, |v, cx| {
            v.data.status = Status::Unavailable("offline".into());
            v.apply(client::Update::default(), cx);
        });
        assert_eq!(changes.get(), 1);
        view.update(cx, |v, cx| {
            v.pin_sample(1); // No recorded ranking, so the panel compares with now.
            v.apply(client::Update::default(), cx);
        });
        assert_eq!(changes.get(), 2);
    }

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
