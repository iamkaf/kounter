//! The Processes screen: the table and its filters, and the details pane with the actions.

use super::kit::{DASH, label, mono};
use super::{Kounter, Page};
use crate::actions::{self, PRIORITIES, Signal};
use crate::client::Detail;
use crate::format;
use crate::graph::Graph;
use crate::procs::{self, Column as Col, Options, Row, Sort, Total, View};
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ClickEvent, Context, Div, Focusable as _, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, IconName, Sizable as _, Size};
use kounter_proto::ProcessInfo;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long after "End process" to offer "Force quit" if the process is still there.
const GRACE: Duration = Duration::from_secs(3);
const ROW_HEIGHT: f32 = 34.;
/// The details pane's width.
const PANE_WIDTH: f32 = 338.;
pub(super) const INLINE_INSPECTOR: f32 = 890.;

/// The rows of the process table, and how they're laid out.
pub struct ProcessTable {
    /// The latest list, as the collector sent it.
    list: Vec<ProcessInfo>,
    /// The filter `list` was fetched with.
    pub(super) filter: String,
    by_pid: HashMap<u32, usize>,
    rows: Vec<Row>,
    pub(super) opts: Options,
    pub(super) selected: Option<u32>,
    /// A list has arrived at least once.
    loaded: bool,
    layout: ColumnLayout,
    peaks: [f64; 4],
}

impl ProcessTable {
    pub fn new(uid: u32) -> Self {
        Self {
            list: Vec::new(),
            filter: String::new(),
            by_pid: HashMap::new(),
            rows: Vec::new(),
            opts: Options {
                view: View::Flat,
                sort: Sort::default(),
                gpu_only: false,
                mine_only: false,
                uid,
                expanded: HashSet::new(),
                collapsed_in_search: None,
            },
            selected: None,
            loaded: false,
            layout: ColumnLayout::new(INLINE_INSPECTOR, Col::Cpu),
            peaks: [0.; 4],
        }
    }

    /// Take a new list, fetched with `filter`.
    pub fn set_processes(&mut self, list: Vec<ProcessInfo>, filter: &str) {
        self.loaded = true;
        if filter != self.filter {
            self.filter = filter.to_owned();
            // A filter shows every match, wherever it sits in the tree.
            self.opts.collapsed_in_search = (!filter.is_empty()).then(HashSet::new);
        }
        self.by_pid = list.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        self.list = list;
        self.relayout();
    }

    pub fn relayout(&mut self) {
        self.rows = procs::rows(&self.list, &self.opts);
        // Compare against rows actually shown, including app totals. A filtered-out
        // process or a collapsed child mustn't flatten every bar on screen.
        let mut peaks = [0_f64; 4];
        for (_, _, t) in (0..self.rows.len()).filter_map(|i| self.usage(i)) {
            for (peak, value) in peaks
                .iter_mut()
                .zip([t.cpu, t.memory as f64, t.gpu, t.disk])
            {
                *peak = peak.max(value);
            }
        }
        self.peaks = peaks;
    }

    fn empty_message(&self) -> &'static str {
        let filtered = !self.filter.is_empty() || self.opts.mine_only;
        if !self.loaded {
            "Waiting for the collector…"
        } else if self.opts.view == View::Apps {
            if filtered || self.opts.gpu_only {
                "No matching desktop applications."
            } else {
                "No desktop applications are running."
            }
        } else if self.opts.gpu_only && !filtered {
            "No processes are using a GPU the collector can read."
        } else {
            "No matching processes."
        }
    }

    pub fn pid_at(&self, row_ix: usize) -> Option<u32> {
        self.rows.get(row_ix).map(|r| r.pid)
    }

    pub fn row_of(&self, pid: u32) -> Option<usize> {
        self.rows.iter().position(|r| r.pid == pid)
    }

    pub fn process(&self, pid: u32) -> Option<&ProcessInfo> {
        self.by_pid.get(&pid).map(|&i| &self.list[i])
    }

    fn toggle(&mut self, pid: u32) {
        let toggled = self
            .opts
            .collapsed_in_search
            .as_mut()
            .unwrap_or(&mut self.opts.expanded);
        if !toggled.remove(&pid) {
            toggled.insert(pid);
        }
        self.relayout();
    }

    fn info(&self, row_ix: usize) -> Option<(&Row, &ProcessInfo)> {
        let row = self.rows.get(row_ix)?;
        Some((row, self.process(row.pid)?))
    }

    /// What a row's numbers say: an app's total, or the process's own.
    fn usage(&self, row_ix: usize) -> Option<(&Row, &ProcessInfo, Total)> {
        let (row, p) = self.info(row_ix)?;
        Some((row, p, row.total.unwrap_or_else(|| Total::of(p))))
    }
}

fn refresh_rows(table: &mut TableState<ProcessTable>, cx: &mut Context<TableState<ProcessTable>>) {
    table.delegate_mut().relayout();
    reselect(table, cx);
    table.scroll_to_row(0, cx);
}

/// Point the table's selection at the selected process's row, wherever it is now.
pub(super) fn reselect(
    state: &mut TableState<ProcessTable>,
    cx: &mut Context<TableState<ProcessTable>>,
) {
    let row = state
        .delegate()
        .selected
        .and_then(|pid| state.delegate().row_of(pid));
    match row {
        Some(ix) if state.selected_row() != Some(ix) => state.set_selected_row(ix, cx),
        Some(_) => {}
        None if state.selected_row().is_some() => state.clear_selection(cx),
        None => {}
    }
}

fn min_width(c: Col) -> f32 {
    match c {
        Col::Name => 100.,
        Col::Pid => 76.,
        Col::Cpu => 72.,
        Col::Memory => 86.,
        Col::Gpu => 62.,
        Col::Disk => 100.,
        Col::Threads => 82.,
    }
}

#[derive(PartialEq)]
struct ColumnLayout {
    columns: &'static [Col],
    name_width: f32,
    extra: f32,
}

impl ColumnLayout {
    fn new(available: f32, sort: Col) -> Self {
        // Keep the active sort visible when opening the inspector or narrowing the window.
        let columns: &[Col] = if available >= 660. {
            &Col::ALL
        } else if sort == Col::Threads {
            &[
                Col::Name,
                Col::Cpu,
                Col::Memory,
                Col::Gpu,
                Col::Disk,
                Col::Threads,
            ]
        } else {
            &Col::ALL[..6]
        };
        // Leave room for the scrollbar and frame. Share spare space among numeric
        // columns, with twice as much going to the name and half to PID and threads.
        let budget = (available - 16.).floor();
        let numeric: f32 = columns[1..].iter().copied().map(min_width).sum();
        let free = budget - numeric;
        let extra = ((free - 180.) / 7.).floor().clamp(0., 120.);
        let mut layout = Self {
            columns,
            name_width: 0.,
            extra,
        };
        let used: f32 = columns[1..].iter().map(|&c| layout.width(c)).sum();
        layout.name_width = (budget - used).max(min_width(Col::Name));
        layout
    }

    fn width(&self, c: Col) -> f32 {
        match c {
            Col::Name => self.name_width,
            Col::Pid | Col::Threads => min_width(c) + (self.extra / 2.).floor(),
            _ => min_width(c) + self.extra,
        }
    }
}

fn column_color(c: Col) -> u32 {
    match c {
        Col::Memory => ACCENT_MEMORY,
        Col::Gpu => ACCENT_GPU,
        Col::Disk => ACCENT_DISK,
        _ => accent(),
    }
}

impl TableDelegate for ProcessTable {
    fn columns_count(&self, _: &App) -> usize {
        self.layout.columns.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let c = self.layout.columns[col_ix];
        Column::new(c.label(), c.label())
            .width(px(self.layout.width(c)))
            .min_width(px(min_width(c)))
            .p_0()
    }

    // Kit puts its sort handler only on the glyph. Own the entire header
    // instead, including the space between the label and the direction arrow.
    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.layout.columns[col_ix];
        let sort = self.opts.sort;
        let active = sort.column == column;
        let direction = if sort.descending {
            "descending"
        } else {
            "ascending"
        };
        div()
            .id(("sort", col_ix))
            .debug_selector(move || format!("sort {}", column.label()))
            .role(gpui::Role::Button)
            .aria_label(if active {
                format!("Sort by {}, {direction}", column.label())
            } else {
                format!("Sort by {}", column.label())
            })
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .gap(px(3.))
            .when(column != Col::Name, |d| d.flex_row_reverse())
            .pl(px(if column == Col::Name { 20. } else { 4. }))
            .pr(px(8.))
            .cursor_pointer()
            .hover(|d| d.bg(hsla(SURFACE_2)).text_color(hsla(TEXT)))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hsla(MUTED))
            .when(active, |d| {
                let color = column_color(column);
                d.bg(alpha(color, 0.10))
                    .text_color(hsla(mix(color, 0xFFFFFF, 0.35)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(
                        matches!(column, Col::Cpu | Col::Gpu | Col::Memory | Col::Disk),
                        |d| {
                            d.tooltip(|w, cx| {
                                Tooltip::new(
                                    "Bars compare usage with the highest value in this list.",
                                )
                                .build(w, cx)
                            })
                        },
                    )
            })
            .child(column.label())
            .when(active, |d| {
                d.child(
                    Icon::new(if sort.descending {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronUp
                    })
                    .with_size(px(14.)),
                )
            })
            .on_click(cx.listener(move |state, _, _, cx| {
                cx.stop_propagation();
                let table = state.delegate_mut();
                let current = table.opts.sort;
                table.opts.sort = Sort {
                    column,
                    descending: if current.column == column {
                        !current.descending
                    } else {
                        column.descending_first()
                    },
                };
                refresh_rows(state, cx);
            }))
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let pid = self.rows.get(row_ix).map_or(0, |r| r.pid);
        div()
            .id(("process", pid))
            .debug_selector(move || format!("process {pid}"))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some((&row, p, t)) = self.usage(row_ix) else {
            return div().into_any_element();
        };
        let cell = div()
            .size_full()
            .flex()
            .items_center()
            .px(px(8.))
            .text_size(px(13.));
        let number = |d: Div| d.justify_end().whitespace_nowrap();
        match self.layout.columns[col_ix] {
            Col::Name => {
                // Always leave the disclosure and some of the name within reach.
                let indent = (f32::from(row.depth) * 16.).min(self.layout.name_width - 100.);
                let pid = row.pid;
                let disclosure = div()
                    .id(("toggle", pid))
                    .debug_selector(move || format!("toggle {pid}"))
                    .w(px(16.))
                    .h_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .text_color(hsla(MUTED))
                    .when(row.children > 0, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.text_color(hsla(TEXT)))
                            .child(
                                Icon::new(if row.expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .with_size(px(13.)),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |state, _, _, cx| {
                                    cx.stop_propagation();
                                    state.delegate_mut().toggle(pid);
                                    reselect(state, cx);
                                    cx.notify();
                                }),
                            )
                    });
                let app = (self.opts.view == View::Apps && row.depth == 0 && !p.app.is_empty())
                    .then(|| p.app.clone());
                let name = SharedString::from(p.name.clone());
                cell.pl(px(indent))
                    .font_features(super::kit::words())
                    .gap(px(4.))
                    .child(disclosure)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .map(|d| {
                                if row.depth == 0 {
                                    d.font_weight(FontWeight::MEDIUM)
                                } else {
                                    d.text_color(hsla(TEXT_2))
                                }
                            })
                            .id(("process-name", pid))
                            .child(name.clone())
                            .tooltip(move |w, cx| {
                                Tooltip::new(format!("{name} · PID {pid}")).build(w, cx)
                            }),
                    )
                    .when_some(app, |d, app| {
                        d.child(
                            div()
                                .flex_shrink(1.)
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(hsla(MUTED))
                                .child(app),
                        )
                    })
                    .into_any_element()
            }
            Col::Pid => number(cell)
                .text_color(hsla(MUTED))
                .child(p.pid.to_string())
                .into_any_element(),
            c @ (Col::Cpu | Col::Memory | Col::Gpu | Col::Disk) => {
                let (index, value, text) = match c {
                    Col::Cpu => (0, t.cpu, format::percent(t.cpu)),
                    Col::Memory => (1, t.memory as f64, format::bytes(t.memory)),
                    Col::Gpu => (
                        2,
                        t.gpu,
                        if t.gpu < 0. {
                            DASH.to_owned()
                        } else {
                            format!("{:.0}%", t.gpu)
                        },
                    ),
                    Col::Disk => (
                        3,
                        t.disk,
                        if t.disk < 0. {
                            DASH.to_owned()
                        } else {
                            format::rate(t.disk)
                        },
                    ),
                    _ => unreachable!(),
                };
                number(cell)
                    .when(value < 0. || (c == Col::Disk && value == 0.), |d| {
                        d.text_color(hsla(MUTED))
                    })
                    .when(self.opts.sort.column == c && value > 0., |d| {
                        let share = (value / self.peaks[index]) as f32;
                        d.relative().font_weight(FontWeight::MEDIUM).child(
                            div()
                                .absolute()
                                .right_0()
                                .top(px(4.))
                                .bottom(px(4.))
                                .w(gpui::relative(share))
                                .rounded_l(px(3.))
                                .bg(alpha(column_color(c), 0.22)),
                        )
                    })
                    .child(text)
                    .into_any_element()
            }
            Col::Threads => number(cell)
                .text_color(hsla(MUTED))
                .child(t.threads.to_string())
                .into_any_element(),
        }
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let Some((_, p, t)) = self.usage(row_ix) else {
            return String::new();
        };
        match self.layout.columns[col_ix] {
            Col::Name => p.name.clone(),
            Col::Pid => p.pid.to_string(),
            Col::Cpu => format::percent(t.cpu),
            Col::Memory => format::bytes(t.memory),
            Col::Gpu if t.gpu < 0.0 => String::new(),
            Col::Gpu => format!("{:.0}%", t.gpu),
            Col::Disk if t.disk < 0. => String::new(),
            Col::Disk => format::rate(t.disk),
            Col::Threads => t.threads.to_string(),
        }
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(label(self.empty_message()))
    }
}

/// What the action area of the details pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    #[default]
    Buttons,
    ConfirmEnd,
    ConfirmKill,
    ConfirmSuspend,
    Priority,
}

/// Processes that Kounter doesn't offer to suspend: itself and its collector (it couldn't
/// show the button to resume them), and the compositor (the desktop would freeze with it).
fn suspendable(d: &Detail) -> bool {
    d.pid != std::process::id()
        && !matches!(
            d.name.as_str(),
            "kounter"
                | "kounter-collector"
                | "kwin_wayland"
                | "kwin_wayland_wrapper"
                | "kwin_x11"
                | "Xwayland"
        )
}

pub(super) enum Pending {
    Priority,
    Signal {
        target: (u32, u64),
        /// End, Kill or Suspend: the ones that ask first.
        signal: Signal,
        // Open once, when asking. Even if the process exits between ticks,
        // confirming must never open a new handle for the same PID.
        handle: std::io::Result<actions::Handle>,
    },
}

/// The Processes screen's own state.
pub struct ProcessesState {
    pub(super) pending: Option<Pending>,
    pub copied: Option<u32>,
    /// The outcome of the last action, for the selected process.
    pub notice: Option<(u32, String)>,
    /// A process sent "End" and when, to offer "Force quit" if it lingers.
    pub ended: Option<(u32, u64, Instant)>,
}

impl ProcessesState {
    pub fn new() -> Self {
        Self {
            pending: None,
            copied: None,
            notice: None,
            ended: None,
        }
    }
}

/// A chip without its text, for chips that show more; `text` names it for tests.
pub(super) fn chip_frame(id: &'static str, text: &'static str, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(text)
        .aria_toggled(on.into())
        .debug_selector(move || format!("chip {text}"))
        .h(px(30.))
        .px(px(12.))
        .flex()
        .items_center()
        .rounded(CONTROL_RADIUS)
        .border_1()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|d| {
            if on {
                // Tinted, outlined and lettered in the accent, so the choice reads at a glance.
                d.bg(alpha(accent(), 0.24))
                    .text_color(hsla(link()))
                    .border_color(hsla(accent()))
            } else {
                d.text_color(hsla(TEXT_2))
                    .border_color(hsla(KBD_LINE))
                    .hover(|s| s.bg(hsla(SURFACE)))
            }
        })
}

fn button(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    styled_button(id, text, false)
}

/// The red button that ends a process.
fn danger(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Stateful<Div> {
    styled_button(id, text, true)
}

fn styled_button(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    danger: bool,
) -> Stateful<Div> {
    let id: SharedString = id.into();
    let selector = format!("button {id}");
    let text = text.into();
    let (bg, line, fg, hover) = if danger {
        (DANGER_BG, DANGER_LINE, DANGER_TEXT, 0x4A2328)
    } else {
        (SURFACE_2, KBD_LINE, TEXT, TRACK)
    };
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(text.clone())
        .debug_selector(move || selector.clone())
        .h(px(32.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(CONTROL_RADIUS)
        .border_1()
        .border_color(hsla(line))
        .bg(hsla(bg))
        .text_color(hsla(fg))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hsla(hover)))
        .child(text)
}

fn tile(name: &'static str, value: String) -> Div {
    div()
        .py(px(5.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w_0()
        .child(label(name).text_size(px(11.)))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(value),
        )
}

impl Kounter {
    /// Follow the ranking into an unfiltered flat list with the same sort.
    pub(super) fn all_processes(
        &mut self,
        column: Col,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.table.update(cx, |t, cx| {
            let table = t.delegate_mut();
            table.opts.view = View::Flat;
            table.opts.sort = Sort {
                column,
                descending: true,
            };
            table.opts.mine_only = false;
            table.opts.gpu_only = false;
            table.selected = None;
            table.relayout();
            t.clear_selection(cx);
            t.refresh(cx);
        });
        self.go(Page::Processes, window, cx);
    }

    /// Give the name column whatever width the window leaves it.
    fn fit_columns(&self, window: &Window, cx: &mut Context<Self>) {
        let mut available = f32::from(super::content_width(window));
        if available >= INLINE_INSPECTOR && self.selected_process(cx).is_some() {
            available -= PANE_WIDTH;
        }
        let table = self.table.read(cx).delegate();
        let layout = ColumnLayout::new(available, table.opts.sort.column);
        if table.layout != layout {
            self.table.update(cx, |t, cx| {
                t.delegate_mut().layout = layout;
                t.refresh(cx);
            });
        }
    }

    fn set_process_options(&mut self, change: impl FnOnce(&mut Options), cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            change(&mut table.delegate_mut().opts);
            refresh_rows(table, cx);
        });
        cx.notify();
    }

    pub(super) fn open_first_match(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let table = self.table.read(cx).delegate();
        // Never open a result for an earlier query while the collector is catching up.
        if table.filter != self.filter_text(cx) || table.rows.is_empty() {
            return false;
        }
        self.table.update(cx, |t, cx| {
            t.focus_handle(cx).focus(window, cx);
            t.set_selected_row(0, cx);
            t.scroll_to_row(0, cx);
        });
        true
    }

    fn toggle_list(&mut self, cx: &mut Context<Self>) {
        let table = self.table.read(cx).delegate();
        if !self.list_paused && (!table.loaded || table.filter != self.filter_text(cx)) {
            return;
        }
        self.list_paused = !self.list_paused;
        if !self.list_paused {
            self.refresh(cx);
        }
        cx.notify();
    }

    pub(super) fn process_controls(&self, width: gpui::Pixels, cx: &mut Context<Self>) -> Div {
        let small = width < px(780.);
        let wide = width >= px(920.);
        let paused = self.list_paused;
        let table = self.table.read(cx).delegate();
        let opts = &table.opts;
        let filters = [("Uses GPU", opts.gpu_only), ("Mine", opts.mine_only)];
        let filtered = opts.gpu_only || opts.mine_only;
        let view = opts.view;
        let state = cx.entity();
        let filters_state = state.clone();
        let mut controls = div()
            .flex()
            .items_center()
            .gap(px(if small { 1. } else { 6. }));
        if width >= px(850.) {
            let (n, one, many) = if filtered || !table.filter.is_empty() {
                (table.rows.len(), "match", "matches")
            } else if view == View::Apps {
                (
                    table.rows.iter().filter(|row| row.depth == 0).count(),
                    "app",
                    "apps",
                )
            } else {
                (table.list.len(), "process", "processes")
            };
            let unit = if n == 1 { one } else { many };
            controls = controls.child(
                if paused {
                    label("List paused").text_color(hsla(WARM))
                } else {
                    label(format!("{} {unit}", crate::format::grouped(n as u64)))
                }
                .mr(px(6.)),
            );
        }
        let views = if wide {
            div()
                .flex()
                .gap(px(2.))
                .bg(hsla(BG))
                .p(px(3.))
                .rounded(CONTROL_RADIUS)
                .children(View::ALL.map(|option| {
                    let active = option == view;
                    div()
                        .id(option.key())
                        .role(gpui::Role::Button)
                        .debug_selector(move || format!("view {}", option.key()))
                        .aria_label(option.label())
                        .aria_toggled(active.into())
                        .flex()
                        .items_center()
                        .px(px(11.))
                        .h(px(26.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hsla(if active { TEXT } else { MUTED }))
                        .when(active, |d| d.bg(hsla(TRACK)))
                        .when(!active, |d| {
                            d.hover(|s| s.bg(hsla(SURFACE_2)).text_color(hsla(TEXT)))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_process_options(|o| o.view = option, cx)
                        }))
                        .child(option.label())
                }))
        } else {
            div().debug_selector(|| "view menu".into()).child(
                Button::new("view")
                    .ghost()
                    .label(view.label())
                    .dropdown_caret(true)
                    .accessibility_label("Process view")
                    .dropdown_menu_with_anchor(
                        gpui::Anchor::TopRight,
                        move |mut menu, window, _| {
                            for option in View::ALL {
                                menu = menu.item(
                                    PopupMenuItem::new(option.label())
                                        .checked(view == option)
                                        .on_click(window.listener_for(
                                            &state,
                                            move |this, _, _, cx| {
                                                this.set_process_options(
                                                    |opts| opts.view = option,
                                                    cx,
                                                );
                                            },
                                        )),
                                );
                            }
                            menu
                        },
                    ),
            )
        };
        let pause_label = if paused { "Resume list" } else { "Pause list" };
        controls
            .child(views)
            .child(
                div()
                    .debug_selector(|| "filter menu".into())
                    .rounded(CONTROL_RADIUS)
                    .when(filtered, |d| d.bg(alpha(accent(), 0.2)))
                    .child(
                        Button::new("filters")
                            .ghost()
                            .icon(Icon::new(super::Lucide::ListFilter))
                            .accessibility_label("Filter processes")
                            .when(!small, |b| {
                                b.label(match filters {
                                    [(_, true), (_, true)] => "Mine + GPU",
                                    [(_, true), _] => "Uses GPU",
                                    [_, (_, true)] => "Mine",
                                    _ => "Filter",
                                })
                                .dropdown_caret(true)
                            })
                            .when(small, |b| b.tooltip("Filter processes"))
                            .dropdown_menu_with_anchor(
                                gpui::Anchor::TopRight,
                                move |mut menu, window, _| {
                                    for (index, (name, enabled)) in filters.into_iter().enumerate()
                                    {
                                        menu = menu.item(
                                            PopupMenuItem::new(name).checked(enabled).on_click(
                                                window.listener_for(
                                                    &filters_state,
                                                    move |this, _, _, cx| {
                                                        this.set_process_options(
                                                            |opts| {
                                                                if index == 0 {
                                                                    opts.gpu_only = !opts.gpu_only;
                                                                } else {
                                                                    opts.mine_only =
                                                                        !opts.mine_only;
                                                                }
                                                            },
                                                            cx,
                                                        );
                                                    },
                                                ),
                                            ),
                                        );
                                    }
                                    menu
                                },
                            ),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "pause list".into())
                    .rounded(CONTROL_RADIUS)
                    .when(paused, |d| d.bg(alpha(WARM, 0.22)))
                    .child(
                        Button::new("pause-list")
                            .ghost()
                            .icon(Icon::new(if paused {
                                super::Lucide::Play
                            } else {
                                super::Lucide::Pause
                            }))
                            .accessibility_label(pause_label)
                            .tooltip(format!("{pause_label} (Space)"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_list(cx))),
                    ),
            )
    }

    pub(super) fn processes_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        self.fit_columns(window, cx);
        let table = self.table.read(cx).delegate();
        let list = div()
            .id("process-list")
            .debug_selector(|| "process list".to_owned())
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                DataTable::new(&self.table)
                    .with_size(Size::Size(px(ROW_HEIGHT)))
                    .header_row_height(px(36.))
                    .stripe(true)
                    .bordered(false)
                    .accessibility_label("Processes"),
            );
        let replace =
            table.selected.is_some() && super::content_width(window) < px(INLINE_INSPECTOR);
        div().size_full().flex().flex_col().child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .when(!replace, |d| d.child(list))
                .when_some(table.selected, |d, pid| {
                    d.child(self.details_pane(pid, !replace, cx))
                }),
        )
    }

    pub(super) fn details_pane(
        &self,
        pid: u32,
        inline: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let pane = div()
            .id("details")
            .debug_selector(|| "inspector".to_owned())
            .bg(hsla(SURFACE))
            .when(inline, |d| d.w(px(PANE_WIDTH)))
            .when(!inline, |d| d.w_full())
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(hsla(LINE_SOFT))
            .flex()
            .flex_col();
        let header = |name, subtitle| {
            div()
                .p(px(16.))
                .flex_none()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(8.))
                .child(heading(name, subtitle).min_w_0())
                .child(
                    div()
                        .id("close-inspector")
                        .debug_selector(|| "close inspector".to_owned())
                        .role(gpui::Role::Button)
                        .aria_label("Close details")
                        .flex_none()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(CONTROL_RADIUS)
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(TRACK)))
                        .on_click(cx.listener(|this, _, _, cx| this.close_details(cx)))
                        .child(Icon::new(IconName::Close).with_size(px(16.))),
                )
        };
        let detail = self.data.detail.as_ref().filter(|d| d.pid == pid);
        let Some(d) = detail else {
            let name = self
                .table
                .read(cx)
                .delegate()
                .process(pid)
                .or_else(|| self.data.processes.iter().find(|p| p.pid == pid))
                .filter(|p| p.state != b'X')
                .map(|p| p.name.clone());
            return pane.child(header(
                name.clone().unwrap_or_else(|| format!("PID {pid}")),
                if self.data.detail_pid != Some(pid) {
                    "Loading…".to_owned()
                } else {
                    "This process has exited.".to_owned()
                },
            ));
        };
        let parent = match &d.parent_name {
            Some(name) => format!("PID {} · parent {} ({name})", d.pid, d.ppid),
            None => format!("PID {} · parent {}", d.pid, d.ppid),
        };
        let cmdline = if d.cmdline.is_empty() {
            format!("[{}]", d.name)
        } else {
            d.cmdline.clone()
        };
        let own = d.uid == self.uid;
        let unreadable = || DASH.to_owned();
        let mut tiles = vec![
            tile(
                if d.pss.is_some() {
                    "Memory (PSS)"
                } else {
                    "Memory"
                },
                format::bytes(d.pss.unwrap_or(d.memory)),
            ),
            tile("Threads", d.threads.to_string()),
            tile("Read", d.read.map(format::rate).unwrap_or_else(unreadable)),
            tile(
                "Write",
                d.write.map(format::rate).unwrap_or_else(unreadable),
            ),
            tile(
                "Started",
                d.start_time.map(format::clock).unwrap_or_else(unreadable),
            ),
            tile("Nice", d.nice.to_string()),
        ];
        if let Some(gpu) = d.gpu {
            tiles.push(tile("GPU", format!("{gpu:.0}%")));
            tiles.push(tile(
                "Video memory",
                d.gpu_memory.map(format::bytes).unwrap_or_else(unreadable),
            ));
        }
        let slots = self
            .data
            .summary
            .as_ref()
            .map_or(60, |s| (60_000 / s.tick_ms.max(1)) as usize);
        let graph = div()
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(label("CPU · last 60 s"))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(accent()))
                            .child(format::percent(d.cpu)),
                    ),
            )
            .child(
                div().h(px(68.)).child(
                    Graph::new(hsla(accent()))
                        .fill(0.30)
                        .auto_scale(1.0)
                        .render(d.cpu_history.clone(), slots),
                ),
            );
        let notice = self
            .processes
            .notice
            .as_ref()
            .filter(|(p, _)| *p == pid)
            .map(|(_, text)| text.clone());
        let status = match d.state {
            b'R' => "Running",
            b'S' => "Sleeping",
            b'I' => "Idle",
            b'T' | b't' => "Stopped",
            b'Z' => "Zombie",
            b'D' => "Waiting for I/O",
            _ => "Other",
        };
        let body = div()
            .id(("inspector-body", pid))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(16.))
                    .pb(px(16.))
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(7.)).rounded_full().bg(hsla(if d.stopped() {
                                WARM
                            } else {
                                OK
                            })))
                            .child(label(status).text_color(hsla(TEXT_2)))
                            .child(label(d.user.clone())),
                    )
                    .child(graph)
                    .child(div().flex().flex_col().children({
                        let mut tiles = tiles.into_iter().map(|t| t.flex_1().flex_basis(px(0.)));
                        std::iter::from_fn(move || {
                            let first = tiles.next()?;
                            Some(
                                div()
                                    .flex()
                                    .gap(px(12.))
                                    .border_b_1()
                                    .border_color(hsla(LINE))
                                    .child(first)
                                    .children(tiles.next()),
                            )
                        })
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(label("Command"))
                            .child(
                                div()
                                    .id("copy-command")
                                    .role(gpui::Role::Button)
                                    .aria_label("Copy command")
                                    .debug_selector(|| "copy command".to_owned())
                                    .text_size(px(12.))
                                    .text_color(hsla(link()))
                                    .cursor_pointer()
                                    .hover(|d| d.text_color(hsla(TEXT)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(d) =
                                            this.data.detail.as_ref().filter(|d| d.pid == pid)
                                        {
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                d.cmdline.clone(),
                                            ));
                                            this.processes.copied = Some(pid);
                                            cx.notify();
                                        }
                                    }))
                                    .when(!d.cmdline.is_empty(), |d| {
                                        d.child(if self.processes.copied == Some(pid) {
                                            "Copied"
                                        } else {
                                            "Copy"
                                        })
                                    }),
                            ),
                    )
                    .child(
                        mono()
                            .text_size(px(12.))
                            .text_color(hsla(TEXT_2))
                            .bg(hsla(BG))
                            .rounded(CONTROL_RADIUS)
                            .p(px(10.))
                            .line_height(px(18.))
                            .child(cmdline),
                    ),
            );
        pane.child(header(d.name.clone(), parent))
            .child(body)
            .child(
                div()
                    .flex_none()
                    .p(px(14.))
                    .border_t_1()
                    .border_color(hsla(LINE))
                    .child(if own {
                        self.actions(d, cx).into_any_element()
                    } else {
                        label(format!(
                            "Owned by {}: Kounter only acts on your own processes.",
                            if d.user.is_empty() {
                                "another user"
                            } else {
                                &d.user
                            }
                        ))
                        .into_any_element()
                    }),
            )
            .when_some(notice, |p, text| {
                p.child(label(text).text_color(hsla(DANGER_TEXT)))
            })
    }

    fn actions(&self, d: &Detail, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pid = d.pid;
        let row = div().flex().flex_wrap().items_center().gap(px(6.));
        match self.pane() {
            Pane::Buttons => {
                let lingering = self.lingering(d);
                let stopped = d.stopped();
                row.when(stopped, |r| {
                    r.child(button("resume", "Resume").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.act(pid, |pid| actions::signal(pid, Signal::Resume), cx);
                        },
                    )))
                })
                .when(!stopped && suspendable(d), |r| {
                    r.child(
                        button("suspend", "Suspend")
                            .on_click(cx.listener(|this, _, _, cx| this.ask(Signal::Suspend, cx))),
                    )
                })
                .child(
                    button("priority", "Priority…").on_click(cx.listener(|this, _, _, cx| {
                        this.processes.pending = Some(Pending::Priority);
                        cx.notify();
                    })),
                )
                .child(div().flex_1())
                .child(if lingering {
                    danger("force-quit", "Force quit")
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Signal::Kill, cx)))
                        .into_any_element()
                } else {
                    danger("end", "End process")
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Signal::End, cx)))
                        .into_any_element()
                })
                .into_any_element()
            }
            pane @ (Pane::ConfirmEnd | Pane::ConfirmKill | Pane::ConfirmSuspend) => {
                let (question, action) = match pane {
                    Pane::ConfirmKill => (
                        format!(
                            "Force {} to quit? It gets no chance to save anything.",
                            d.name
                        ),
                        "Force quit",
                    ),
                    Pane::ConfirmSuspend => (
                        format!(
                            "Suspend {}? It stops responding until you resume it here.",
                            d.name
                        ),
                        "Suspend",
                    ),
                    _ => (
                        format!("End {}? Unsaved work in it may be lost.", d.name),
                        "End process",
                    ),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(CONTROL_RADIUS)
                    .border_1()
                    .border_color(hsla(DANGER_LINE))
                    .child(div().text_size(px(13.)).child(question))
                    .child(
                        row.child(label("Enter confirms · Esc cancels"))
                            .child(div().flex_1())
                            .child(button("cancel", "Cancel").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.processes.pending = None;
                                    cx.notify();
                                },
                            )))
                            .child(
                                danger("confirm", action)
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                            ),
                    )
                    .into_any_element()
            }
            Pane::Priority => {
                let tids = if d.tids.is_empty() {
                    vec![pid]
                } else {
                    d.tids.clone()
                };
                let current = d.nice;
                let floor = actions::nice_floor(current);
                let offered = PRIORITIES.iter().filter(|&&(_, nice)| nice >= floor);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(if floor > PRIORITIES[0].1 {
                        "Priority (nice value). Raising it needs administrator rights."
                    } else {
                        "Priority (nice value)"
                    }))
                    .child(row.children(offered.map(|&(name, nice)| {
                        let tids = tids.clone();
                        button(format!("nice {nice}"), format!("{name} ({nice})"))
                            .when(nice == current, |b| {
                                b.border_color(hsla(accent())).text_color(gpui::white())
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.processes.pending = None;
                                let tids = tids.clone();
                                this.act(pid, move |_| actions::set_nice(&tids, nice), cx);
                            }))
                    })))
                    .child(
                        div()
                            .flex()
                            .child(button("cancel", "Cancel").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.processes.pending = None;
                                    cx.notify();
                                },
                            ))),
                    )
                    .into_any_element()
            }
        }
    }

    /// Whether `d` was sent "End" a while ago and hasn't quit: the next step is Force quit.
    fn lingering(&self, d: &Detail) -> bool {
        self.processes.ended.is_some_and(|(p, start, at)| {
            p == d.pid && Some(start) == d.start_time && at.elapsed() >= GRACE
        })
    }

    pub fn pane(&self) -> Pane {
        match self.processes.pending {
            None => Pane::Buttons,
            Some(Pending::Priority) => Pane::Priority,
            Some(Pending::Signal {
                signal: Signal::Kill,
                ..
            }) => Pane::ConfirmKill,
            Some(Pending::Signal {
                signal: Signal::Suspend,
                ..
            }) => Pane::ConfirmSuspend,
            Some(Pending::Signal { .. }) => Pane::ConfirmEnd,
        }
    }

    fn end_target(&self, cx: &App) -> Option<(u32, u64)> {
        let d = self.data.detail.as_ref()?;
        if d.uid != self.uid
            || d.pid != self.selected_process(cx)?
            || matches!(d.state, b'X' | b'Z')
        {
            return None;
        }
        Some((d.pid, d.start_time?))
    }

    /// Ask before sending `signal` (End, Kill or Suspend) to the selected process.
    fn ask(&mut self, signal: Signal, cx: &mut Context<Self>) {
        if let Some(target) = self.end_target(cx) {
            self.processes.pending = Some(Pending::Signal {
                target,
                signal,
                handle: actions::Handle::open(target.0),
            });
        } else if let Some(pid) = self.selected_process(cx) {
            self.processes.notice = Some((pid, "Cannot verify the process identity.".into()));
        }
        cx.notify();
    }

    pub(super) fn check_confirmation(&mut self, cx: &mut Context<Self>) {
        if let Some(Pending::Signal { target, .. }) = self.processes.pending
            && self.end_target(cx) != Some(target)
        {
            self.close_details(cx);
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        self.check_confirmation(cx);
        let Some(Pending::Signal {
            target: (pid, start),
            signal,
            handle,
        }) = self.processes.pending.take()
        else {
            return;
        };
        if self.act(pid, |_| handle?.send(signal), cx) && signal == Signal::End {
            self.processes.ended = Some((pid, start, Instant::now()));
        }
    }

    pub(super) fn close_details(&mut self, cx: &mut Context<Self>) {
        if self.inspected.take().is_some() {
            self._detail = None;
            self.processes.pending = None;
            cx.notify();
            return;
        }
        self.table.update(cx, |t, cx| {
            t.delegate_mut().selected = None;
            t.clear_selection(cx);
        });
        self.processes.pending = None;
        self._detail = None;
        cx.notify();
    }

    /// Delete, Enter and Escape on the Processes screen. Returns whether the key was used.
    pub(super) fn processes_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if key == "space" && self.page == Page::Processes && self.processes.pending.is_none() {
            self.toggle_list(cx);
            return true;
        }
        if key == "escape"
            && self.processes.pending.is_none()
            && self.selected_process(cx).is_some()
        {
            self.close_details(cx);
            return true;
        }
        let Some(d) = self
            .data
            .detail
            .as_ref()
            .filter(|d| Some(d.pid) == self.selected_process(cx))
        else {
            return false;
        };
        match (key, self.pane()) {
            ("delete", Pane::Buttons) if d.uid == self.uid => {
                let signal = if self.lingering(d) {
                    Signal::Kill
                } else {
                    Signal::End
                };
                self.ask(signal, cx);
            }
            ("enter", Pane::ConfirmEnd | Pane::ConfirmKill | Pane::ConfirmSuspend) => {
                self.confirm(cx)
            }
            ("escape", pane) if pane != Pane::Buttons => self.processes.pending = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Run an action on `pid`, note a failure, and refresh the details. Returns success.
    fn act(
        &mut self,
        pid: u32,
        action: impl FnOnce(u32) -> std::io::Result<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = action(pid);
        self.processes.notice = result.as_ref().err().map(|e| (pid, actions::describe(e)));
        self.refresh_detail(cx);
        cx.notify();
        result.is_ok()
    }
}

fn heading(name: String, subtitle: String) -> Div {
    div()
        .font_features(super::kit::words())
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(name),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(hsla(MUTED))
                .child(subtitle),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, name: &str) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            uid: 1000,
            name: name.to_owned(),
            state: b'S',
            // Lower PIDs busier, so the order is fixed.
            cpu: f64::from(100 - pid),
            memory: 1 << 20,
            gpu: -1.0,
            disk: 0.0,
            threads: 1,
            app: String::new(),
        }
    }

    /// editor (10) → helper (11); shell (20).
    fn machine() -> Vec<ProcessInfo> {
        vec![p(10, 1, "editor"), p(11, 10, "helper"), p(20, 1, "shell")]
    }

    fn pids(t: &ProcessTable) -> Vec<u32> {
        t.rows.iter().map(|r| r.pid).collect()
    }

    #[test]
    fn resizing_preserves_the_sort_and_fits_every_header() {
        for sort in Col::ALL {
            for available in [
                518.,
                INLINE_INSPECTOR - PANE_WIDTH,
                560.,
                659.,
                660.,
                1038.,
                1280.,
                1920.,
            ] {
                let layout = ColumnLayout::new(available, sort);
                assert!(layout.columns.contains(&sort));
                let used: f32 = layout.columns.iter().map(|&c| layout.width(c)).sum();
                assert_eq!(used, available - 16.);
            }
        }
    }

    #[test]
    fn usage_bars_compare_only_displayed_processes() {
        let mut t = ProcessTable::new(1000);
        t.opts.mine_only = true;
        let mut hidden = p(1, 0, "other");
        hidden.uid = 0;
        let mut shown = p(2, 0, "mine");
        shown.cpu = 2.5;
        t.set_processes(vec![hidden, shown], "");
        assert_eq!(t.peaks[0], 2.5);
    }

    #[test]
    fn filters_do_not_imply_that_no_apps_are_running() {
        let mut t = ProcessTable::new(1000);
        t.opts.view = View::Apps;
        t.set_processes(vec![], "");
        assert_eq!(t.empty_message(), "No desktop applications are running.");
        t.opts.gpu_only = true;
        assert_eq!(t.empty_message(), "No matching desktop applications.");
        t.opts.gpu_only = false;
        t.set_processes(vec![], "editor");
        assert_eq!(t.empty_message(), "No matching desktop applications.");
    }

    #[test]
    fn live_rows_track_new_processes_exits_and_pid_reuse() {
        let mut t = ProcessTable::new(1000);
        t.set_processes(machine(), "");
        assert_eq!(pids(&t), vec![10, 11, 20]);
        t.set_processes(vec![p(20, 1, "shell"), p(15, 1, "new")], "");
        assert_eq!(pids(&t), vec![15, 20]);
        assert!(t.process(10).is_none());
        t.set_processes(vec![p(20, 1, "shell"), p(10, 1, "worker")], "");
        assert_eq!(t.info(0).unwrap().1.name, "worker");
        assert_eq!(t.info(1).unwrap().1.name, "shell");
    }

    #[test]
    fn collapsing_a_search_result_does_not_change_the_unfiltered_tree() {
        let mut t = ProcessTable::new(1000);
        t.opts.view = View::Tree;
        t.set_processes(machine(), "");
        assert_eq!(pids(&t), vec![10, 20]);
        t.set_processes(machine(), "e");
        assert_eq!(pids(&t), vec![10, 11, 20]);
        t.toggle(10);
        t.set_processes(machine(), "e");
        assert_eq!(pids(&t), vec![10, 20]);
        t.set_processes(machine(), "ed");
        assert_eq!(pids(&t), vec![10, 11, 20]);
        t.set_processes(machine(), "");
        assert_eq!(pids(&t), vec![10, 20]);
    }
}
