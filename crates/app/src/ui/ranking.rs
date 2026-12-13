//! A live ranking next to the graphs. Opening details keeps the graph and time range in place.
use super::{Kounter, TOP_ROWS, kit};
use crate::procs::Column;
use crate::{client::Data, format, theme::*};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_component::{Icon, IconName, Sizable as _};
use kounter_proto::{ProcessInfo, sort};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum Rank {
    Cpu,
    Memory,
    Gpu,
    Disk,
}

impl Rank {
    /// What a page ranks processes by.
    pub(super) fn for_page(page: super::Page) -> Self {
        match page {
            super::Page::Gpu => Self::Gpu,
            super::Page::Memory => Self::Memory,
            super::Page::Disks => Self::Disk,
            _ => Self::Cpu,
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Cpu => sort::CPU,
            Self::Memory => sort::MEMORY,
            Self::Gpu => sort::GPU,
            Self::Disk => sort::DISK,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Gpu => "GPU",
            Self::Disk => "Disk",
        }
    }

    fn value(self, p: &ProcessInfo) -> f64 {
        match self {
            Self::Cpu => p.cpu,
            Self::Memory => p.memory as f64,
            Self::Gpu => p.gpu,
            Self::Disk => p.disk,
        }
    }

    fn text(self, p: &ProcessInfo) -> String {
        match self {
            Self::Cpu => format::percent(p.cpu),
            Self::Memory => format::bytes(p.memory),
            Self::Gpu => format!("{:.0}%", p.gpu),
            Self::Disk if p.disk < 0. => kit::DASH.to_owned(),
            Self::Disk => format::rate(p.disk),
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Cpu => accent(),
            Self::Memory => ACCENT_MEMORY,
            Self::Gpu => ACCENT_GPU,
            Self::Disk => ACCENT_DISK,
        }
    }
}

impl Kounter {
    /// On narrow windows let either the graphs or the process list use the full width.
    pub(super) fn ranking_toggle(&self, cx: &mut Context<Self>) -> impl gpui::IntoElement + use<> {
        let open = self.ranking_open;
        let title = if open {
            self.page.label()
        } else if self.history.frozen.is_some() && self.history.recording().is_none() {
            "Compare with now"
        } else {
            "Top processes"
        };
        div()
            .id("toggle-ranking")
            .debug_selector(|| "toggle ranking".into())
            .role(gpui::Role::Button)
            .aria_label(title)
            .flex_none()
            .h(px(40.))
            .px(px(16.))
            .border_t_1()
            .border_color(hsla(LINE))
            .bg(hsla(SURFACE))
            .text_color(hsla(TEXT_2))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .hover(|d| d.bg(hsla(SURFACE_2)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.ranking_open = !this.ranking_open;
                if this.inspected.is_some() {
                    this.close_details(cx);
                }
                cx.notify();
            }))
            .child(title)
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronUp
                })
                .with_size(px(16.)),
            )
    }

    pub(super) fn ranking(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = f32::from(window.viewport_size().width);
        let narrow = width < super::SIDE_BY_SIDE;
        let side = div()
            .debug_selector(|| "ranking panel".into())
            .flex_none()
            .when(narrow, |d| d.size_full())
            .when(!narrow, |d| {
                d.w(px((width * 0.285).clamp(312., 392.)))
                    .h_full()
                    .border_l_1()
            })
            .border_color(hsla(LINE))
            .bg(hsla(SURFACE))
            .flex()
            .flex_col();
        if let Some(pid) = self.inspected {
            return side.child(self.details_pane(pid, false, cx));
        }
        let by = self.rank;
        let view = cx.entity();
        let picker = div().debug_selector(|| "ranking metric".into()).child(
            Button::new("rank")
                .ghost()
                .label(by.label())
                .dropdown_caret(true)
                .accessibility_label("Rank processes by")
                .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |mut menu, window, _| {
                    for rank in [Rank::Cpu, Rank::Memory, Rank::Gpu, Rank::Disk] {
                        menu = menu.item(
                            PopupMenuItem::new(rank.label())
                                .checked(rank == by)
                                .on_click(window.listener_for(&view, move |this, _, _, cx| {
                                    if this.rank != rank {
                                        this.rank = rank;
                                        this.history = super::overview::HistoryView::default();
                                        if this.proxy.is_some() {
                                            this.data.processes.clear();
                                        }
                                        this.refresh(cx);
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    menu
                }),
        );
        let paused = self.history.frozen.is_some();
        let recording = self.history.recording();
        let source = if paused {
            recording.unwrap_or_default()
        } else {
            &self.data.processes
        };
        let mut list: Vec<_> = source.iter().filter(|p| by.value(p) >= 0.).collect();
        list.sort_by(|a, b| by.value(b).total_cmp(&by.value(a)));
        list.truncate(TOP_ROWS as usize);
        // A full bar is the whole machine (all of the CPU, the GPU or the memory), so a bar
        // reads as a share of it, not as a share of the busiest process. Disk has no such
        // top: its bars compare with the busiest, from 1 MB/s.
        let mem_total = self.data.summary.as_ref().map_or(0, |s| s.mem_total);
        let peak = match by {
            Rank::Cpu | Rank::Gpu => 100.,
            Rank::Memory if mem_total > 0 => mem_total as f64,
            Rank::Memory | Rank::Disk => list
                .first()
                .map_or(1., |p| by.value(p))
                .max(if by == Rank::Disk { 1e6 } else { 1. }),
        };
        let rows = list.iter().map(|p| {
            let pid = p.pid;
            div()
                .id(("ranked", pid))
                .debug_selector(move || {
                    if paused {
                        format!("recorded {pid}")
                    } else {
                        format!("ranked {pid}")
                    }
                })
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(7.))
                .h(px(55.))
                .flex_none()
                .px(px(20.))
                .when(!paused, |row| {
                    row.role(gpui::Role::Button)
                        .aria_label(format!("Inspect {}, PID {pid}", p.name))
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(SURFACE_2)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inspected = Some(pid);
                            this.processes.copied = None;
                            this.processes.pending = None;
                            this.refresh_detail(cx);
                            cx.notify();
                        }))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(
                            div()
                                .font_features(kit::words())
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(p.name.clone()),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(px(13.))
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .child(by.text(p)),
                        ),
                )
                .child(kit::meter((by.value(p) / peak) as f32, by.color(), 3.))
        });
        let missing = paused && recording.is_none();
        let body = div()
            .id(("ranking", by as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when(!missing, |d| d.children(rows))
            .when(list.is_empty() && !missing, |d| {
                d.child(kit::empty(if self.data.summary.is_none() {
                    "Connecting…"
                } else if by == Rank::Gpu {
                    "No GPU processes"
                } else {
                    "No processes"
                }))
            })
            .when_some(
                self.history.frozen.as_deref().filter(|_| missing),
                |d, snapshot| {
                    let offset = self.history.pinned.or(self.history.cursor).unwrap_or(0);
                    d.child(comparison(snapshot, &self.data, offset))
                },
            );
        side.child(
            div()
                .h(px(60.))
                .flex_none()
                .pl(px(20.))
                .pr(px(14.))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if missing { "Usage" } else { "Top processes" }),
                )
                .when(!paused, |d| d.child(picker))
                .when(paused && !missing, |d| {
                    d.child(kit::label(by.label()).pr(px(6.)))
                }),
        )
        .child(body)
        .child(
            div()
                .id("all-processes")
                .role(gpui::Role::Button)
                .aria_label("Show all processes")
                .debug_selector(|| "all processes".to_owned())
                .flex()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(hsla(LINE))
                .px(px(20.))
                .h(px(50.))
                .flex_none()
                .text_color(hsla(link()))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(|s| s.bg(hsla(SURFACE_2)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let column = match by {
                        Rank::Cpu => Column::Cpu,
                        Rank::Memory => Column::Memory,
                        Rank::Gpu => Column::Gpu,
                        Rank::Disk => Column::Disk,
                    };
                    this.all_processes(column, window, cx);
                }))
                .child(if paused {
                    "Live processes"
                } else {
                    "All processes"
                })
                .child(Icon::new(IconName::ArrowRight).with_size(px(16.))),
        )
    }
}

/// A collector may have hours of resource history before this window acquired
/// its first process list. Compare real readings without attributing them to a PID.
fn comparison(then: &Data, now: &Data, offset: usize) -> Div {
    let rows = [
        ("CPU", &then.cpu, &now.cpu, false),
        ("Memory", &then.mem, &now.mem, false),
        ("GPU", &then.gpu, &now.gpu, false),
        ("Disk read", &then.disk_read, &now.disk_read, true),
        ("Disk write", &then.disk_write, &now.disk_write, true),
        ("Download", &then.net_down, &now.net_down, true),
        ("Upload", &then.net_up, &now.net_up, true),
    ];
    let value = |s: String| div().text_right().flex_1().child(s);
    let mut panel = div()
        .debug_selector(|| "usage comparison".into())
        .w_full()
        .px(px(20.))
        .flex()
        .flex_col()
        .text_size(px(13.))
        .child(
            div()
                .flex()
                .pb(px(8.))
                .text_color(hsla(MUTED))
                .child(div().w(px(76.)))
                .child(value("Then".into()))
                .child(value("Now".into())),
        );
    for (name, past, current, rate) in rows {
        if past.is_empty() && current.is_empty() {
            continue;
        }
        let reading = |n: Option<f32>| {
            n.map_or_else(
                || kit::DASH.to_owned(),
                |n| {
                    if rate {
                        format::rate(n.into())
                    } else {
                        format::percent(n.into())
                    }
                },
            )
        };
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .h(px(42.))
                .border_t_1()
                .border_color(hsla(LINE))
                .child(div().w(px(76.)).text_color(hsla(TEXT_2)).child(name))
                .child(value(reading(past.sample_at_offset(offset))))
                .child(value(reading(current.latest())).text_color(hsla(MUTED))),
        );
    }
    panel.child(
        kit::label("No process data for this time")
            .debug_selector(|| "missing ranking".into())
            .pt(px(20.)),
    )
}
