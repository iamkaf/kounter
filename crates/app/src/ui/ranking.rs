//! A live ranking next to the graphs. Opening details keeps the graph and time range in place.
use super::{Kounter, TOP_ROWS, kit};
use crate::procs::Column;
use crate::{client::Status, format, theme::*};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};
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
    pub(super) fn ranking(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let width = (f32::from(window.viewport_size().width) * 0.29).clamp(312., 420.);
        let side = div()
            .w(px(width))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(hsla(LINE))
            .bg(hsla(SURFACE))
            .flex()
            .flex_col();
        if let Some(pid) = self.inspected {
            return side.child(self.details_pane(pid, cx));
        }
        let by = self.rank;
        let tabs = [Rank::Cpu, Rank::Memory, Rank::Gpu, Rank::Disk].map(|rank| {
            let active = rank == by;
            div()
                .id(("rank", rank as usize))
                .role(gpui::Role::RadioButton)
                .aria_label(rank.label())
                .aria_toggled(active.into())
                .debug_selector(move || format!("rank {}", rank.label()))
                .flex_1()
                .flex()
                .justify_center()
                .items_center()
                .h(px(29.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .when(active, |d| d.bg(hsla(TRACK)).text_color(hsla(TEXT)))
                .when(!active, |d| {
                    d.text_color(hsla(MUTED))
                        .hover(|s| s.text_color(hsla(TEXT)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.rank != rank {
                        this.rank = rank;
                        this.history = super::overview::HistoryView::default();
                        if this.proxy.is_some() {
                            this.data.processes.clear();
                        }
                        this.refresh(cx);
                        cx.notify();
                    }
                }))
                .child(rank.label())
        });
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
        let peak = list.first().map_or(1., |p| by.value(p)).max(match by {
            Rank::Cpu | Rank::Gpu => 10.,
            Rank::Disk => 1e6,
            Rank::Memory => 1.,
        });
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
                .h(px(52.))
                .flex_none()
                .px(px(22.))
                .when(!paused, |row| {
                    row.role(gpui::Role::Button)
                        .aria_label(format!("Inspect {}, PID {pid}", p.name))
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(SURFACE_2)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inspected = Some(pid);
                            this.processes.copied = None;
                            this.processes.pane = super::Pane::Buttons;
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
                        .child(
                            kit::mono()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(hsla(MUTED))
                                .child(pid.to_string()),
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
        side.child(
            div()
                .px(px(22.))
                .pt(px(20.))
                .pb(px(9.))
                .flex()
                .flex_col()
                .gap(px(15.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Top processes"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .text_color(hsla(MUTED))
                                .when(paused, |d| d.text_color(hsla(WARM)).child("Snapshot"))
                                .when(!paused && self.data.status == Status::Running, |d| {
                                    d.child(div().size(px(6.)).rounded_full().bg(hsla(OK)))
                                        .child("Live")
                                }),
                        ),
                )
                .when(paused, |d| {
                    d.child(kit::label(format!(
                        "Ranked by {} at the selected time",
                        by.label()
                    )))
                })
                .when(!paused, |d| {
                    d.child(
                        div()
                            .flex()
                            .rounded(px(7.))
                            .p(px(3.))
                            .bg(hsla(BG))
                            .children(tabs),
                    )
                }),
        )
        .child(
            div()
                .id(("ranking", by as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows)
                .when(list.is_empty(), |d| {
                    d.p(px(16.))
                        .child(kit::empty(if paused && recording.is_none() {
                            "No recording here. Overview saves one minute of the active ranking."
                        } else if self.data.summary.is_none() {
                            "Waiting for the collector…"
                        } else if by == Rank::Gpu {
                            "No GPU processes"
                        } else {
                            "No processes"
                        }))
                }),
        )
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
                .px(px(22.))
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
                    "View live processes".to_owned()
                } else {
                    self.data
                        .summary
                        .as_ref()
                        .and_then(|s| s.processes)
                        .map_or_else(
                            || "All processes".to_owned(),
                            |n| format!("View all {n} processes"),
                        )
                })
                .child(Icon::new(IconName::ArrowRight).with_size(px(16.))),
        )
    }
}
