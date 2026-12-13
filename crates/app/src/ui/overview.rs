//! Synchronized history tracks. The cursor addresses a sample counting back from the right.
use super::{
    Kounter, Page,
    kit::{self, DASH},
};
use crate::{
    client::Data,
    format,
    graph::{Graph, nice_max},
    theme::*,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Bounds, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, px, relative,
};
use gpui_component::{Icon, IconName, Sizable as _};
use kounter_proto::ProcessInfo;
use std::{cell::Cell, collections::VecDeque, rc::Rc};

#[derive(Default)]
pub(super) struct HistoryView {
    pub(super) frozen: Option<Box<Data>>,
    pub(super) cursor: Option<usize>,
    pub(super) pinned: Option<usize>,
    // Only rankings returned for actual ticks on this page, never a guessed
    // ranking derived by sorting the top N of a different metric.
    samples: VecDeque<(u64, Vec<ProcessInfo>)>,
    tick: Option<u32>,
}

impl HistoryView {
    pub(super) fn record(&mut self, data: &Data) {
        if self.frozen.is_some() {
            return;
        }
        let Some(seq) = data.last_seq() else { return };
        if data.last_tick() != self.tick || self.samples.back().is_some_and(|(last, _)| seq < *last)
        {
            self.samples.clear();
        }
        self.tick = data.last_tick();
        if self.samples.back().is_some_and(|(last, _)| seq == *last) {
            return;
        }
        let count = data.samples(60).min(240) as u64;
        while self
            .samples
            .front()
            .is_some_and(|(first, _)| seq - first >= count)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((
            seq,
            data.processes
                .iter()
                .take(super::TOP_ROWS as usize)
                .cloned()
                .collect(),
        ));
    }

    pub(super) fn recording(&self) -> Option<&[ProcessInfo]> {
        let frozen = self.frozen.as_ref()?;
        let offset = self.cursor.or(self.pinned).unwrap_or(0);
        if offset == 0 {
            return Some(&frozen.processes);
        }
        let seq = frozen.last_seq()?.checked_sub(offset as u64)?;
        self.samples
            .iter()
            .rev()
            .find(|(i, _)| *i == seq)
            .map(|(_, list)| list.as_slice())
    }

    fn snapshot(&mut self, data: &Data) {
        if self.frozen.is_none() {
            self.frozen = Some(Box::new(Data {
                summary: data.summary.clone(),
                cpu: data.cpu.clone(),
                mem: data.mem.clone(),
                gpu: data.gpu.clone(),
                disk_read: data.disk_read.clone(),
                disk_write: data.disk_write.clone(),
                net_down: data.net_down.clone(),
                net_up: data.net_up.clone(),
                processes: data.processes.clone(),
                ..Data::default()
            }));
        }
    }
}

impl Kounter {
    fn pause_history(&mut self) {
        self.history.snapshot(&self.data);
        self.inspected = None;
        self._detail = None;
        self.processes.pending = None;
    }

    pub fn pin_sample(&mut self, offset: usize) {
        self.pause_history();
        let snapshot = self.history.frozen.as_deref().unwrap_or(&self.data);
        let slots = snapshot.samples(self.range.seconds());
        self.history.pinned = Some(offset.min(slots.saturating_sub(1)));
        self.history.cursor = None;
    }

    pub(super) fn toggle_history(&mut self, cx: &mut Context<Self>) {
        if self.history.frozen.take().is_none() && self.data.summary.is_some() {
            self.pause_history();
        }
        self.history.pinned = None;
        self.history.cursor = None;
        cx.notify();
    }

    pub(super) fn timeline_controls(&self, small: bool, cx: &mut Context<Self>) -> Div {
        let paused = self.history.frozen.is_some();
        let offset = self.history.cursor.or(self.history.pinned);
        let tick = self
            .history
            .frozen
            .as_deref()
            .unwrap_or(&self.data)
            .last_tick()
            .unwrap_or(1000);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                kit::label(match offset {
                    Some(i) => {
                        let ms = i as u32 * tick;
                        if ms >= 60_000 {
                            format!("−{}m {:02}s", ms / 60_000, ms / 1000 % 60)
                        } else if ms.is_multiple_of(1000) {
                            format!("−{}s", ms / 1000)
                        } else {
                            format!("−{:.2}s", ms as f32 / 1000.)
                        }
                    }
                    _ if paused => "Paused".into(),
                    _ => String::new(),
                })
                .text_color(hsla(if paused { WARM } else { TEXT_2 })),
            )
            .child(self.range_picker(cx))
            .child(
                div()
                    .id("pause-history")
                    .debug_selector(move || {
                        if paused {
                            "resume history".to_owned()
                        } else {
                            "pause history".to_owned()
                        }
                    })
                    .role(gpui::Role::Button)
                    .aria_label(if paused {
                        "Resume graphs"
                    } else {
                        "Pause graphs"
                    })
                    .aria_toggled(paused.into())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .w(px(if small { 32. } else { 86. }))
                    .rounded(CONTROL_RADIUS)
                    .bg(hsla(if paused { TRACK } else { SURFACE }))
                    .hover(|s| s.bg(hsla(KBD_LINE)))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_history(cx)))
                    .child(
                        Icon::new(if paused {
                            super::Lucide::Play
                        } else {
                            super::Lucide::Pause
                        })
                        .with_size(px(14.)),
                    )
                    .when(!small, |d| d.child(if paused { "Resume" } else { "Pause" })),
            )
    }

    pub(super) fn overview(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let d = self.history.frozen.as_deref().unwrap_or(&self.data);
        crate::graph::set_newest(d.last_seq().unwrap_or(0));
        let paused = self.history.frozen.is_some();
        let compact = window.viewport_size().height < px(760.);
        let short = window.viewport_size().height < px(570.);
        let s = d.summary.as_ref();
        let slots = d.samples(self.range.seconds()).max(2);
        let offset = self
            .history
            .cursor
            .or(self.history.pinned)
            .map(|i| i.min(slots - 1));
        let label_width = if window.viewport_size().width < px(800.) {
            138.
        } else {
            164.
        };
        let mut tracks = Vec::new();
        for page in [
            Page::Cpu,
            Page::Memory,
            Page::Gpu,
            Page::Disks,
            Page::Network,
        ] {
            let gpu = s.and_then(|s| s.gpu.as_ref());
            if page == Page::Gpu && s.is_some() && gpu.is_none() {
                continue;
            }
            let (color, values, other) = match page {
                Page::Cpu => (accent(), &d.cpu, None),
                Page::Memory => (ACCENT_MEMORY, &d.mem, None),
                Page::Gpu => (ACCENT_GPU, &d.gpu, None),
                Page::Disks => (ACCENT_DISK, &d.disk_read, Some(&d.disk_write)),
                Page::Network => (ACCENT_NETWORK, &d.net_down, Some(&d.net_up)),
                _ => unreachable!(),
            };
            let values = values.last(slots);
            let other = other.map(|v| v.last(slots));
            let sample = |values: &[f32]| {
                values
                    .iter()
                    .rev()
                    .nth(offset.unwrap_or(0))
                    .copied()
                    .map(f64::from)
            };
            let reading = |current: Option<f64>| {
                if offset.is_some() {
                    sample(&values)
                } else {
                    current
                }
            };
            let pct = |v: Option<f64>| v.map_or_else(|| DASH.to_owned(), format::percent);
            let (value, note) = match page {
                Page::Cpu => (pct(reading(s.map(|s| s.cpu))), String::new()),
                Page::Memory => {
                    let used = reading(s.map(|s| s.mem_percent()));
                    (
                        pct(used),
                        s.zip(used).map_or_else(String::new, |(s, v)| {
                            format!(
                                "{} / {}",
                                format::gib((v * s.mem_total as f64 / 100.) as u64),
                                format::bytes(s.mem_total)
                            )
                        }),
                    )
                }
                Page::Gpu => (pct(reading(gpu.map(|g| g.load))), String::new()),
                _ => {
                    let (a, b, verb) = if page == Page::Disks {
                        (
                            s.and_then(|s| s.disk_read),
                            s.and_then(|s| s.disk_write),
                            "Write",
                        )
                    } else {
                        (s.and_then(|s| s.net_down), s.and_then(|s| s.net_up), "Up")
                    };
                    let b = if offset.is_some() {
                        other.as_deref().and_then(sample)
                    } else {
                        b
                    };
                    let rate = |v: Option<f64>| v.map_or_else(|| DASH.to_owned(), format::rate);
                    (rate(reading(a)), format!("{verb}   {}", rate(b)))
                }
            };
            let max = if let Some(second) = &other {
                nice_max(
                    values.iter().chain(second).copied(),
                    if page == Page::Network {
                        16_000.
                    } else {
                        100_000.
                    },
                )
            } else {
                100.
            };
            let name = match page {
                Page::Disks => "Disk read",
                Page::Network => "Download",
                _ => page.label(),
            };
            let title = div()
                .id(("track", page as usize))
                .role(gpui::Role::Button)
                .aria_label(page.label())
                .debug_selector(move || format!("stat {}", page.label()))
                .h_full()
                .w(px(label_width))
                .flex_none()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(if short {
                    0.
                } else if compact {
                    2.
                } else {
                    5.
                }))
                .cursor_pointer()
                .hover(|s| s.text_color(hsla(color)))
                .on_click(cx.listener(move |this, _, w, cx| this.go(page, w, cx)))
                .child(
                    div()
                        .flex()
                        .gap(px(7.))
                        .items_center()
                        .text_color(hsla(color))
                        .text_size(px(14.))
                        .line_height(px(17.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name)
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .with_size(px(13.))
                                .text_color(hsla(MUTED)),
                        ),
                )
                .child(
                    reading_label(value, compact)
                        .when(short, |d| d.line_height(px(24.)).text_size(px(20.))),
                )
                .when(!note.is_empty(), |d| {
                    d.child(kit::label(note).line_height(px(15.)).truncate())
                });
            let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
            let area = bounds.clone();
            let sample_at = move |x: Pixels| {
                let b = area.get();
                let frac = f32::from(x - b.left()) / f32::from(b.size.width).max(1.);
                ((1. - frac.clamp(0., 1.)) * (slots - 1) as f32).round() as usize
            };
            let hover = sample_at.clone();
            let marker = offset.unwrap_or(0);
            let x = 1. - marker as f32 / (slots - 1) as f32;
            let y = sample(&values).map(|v| 1. - (v as f32 / max).clamp(0., 1.));
            let layer = |v, c, fill, w| {
                div().absolute().inset_0().child(
                    Graph::new(hsla(c))
                        .max(max)
                        .line_width(w)
                        .fill(fill)
                        .render(v, slots),
                )
            };
            let plot = div()
                .id(("plot", page as usize))
                .debug_selector(move || format!("plot {}", page.label()))
                .relative()
                .flex_1()
                .h_full()
                .min_w_0()
                .cursor_crosshair()
                .on_mouse_move(
                    cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                        if this.history.pinned.is_some() {
                            return;
                        }
                        let i = hover(event.position.x);
                        if this.history.cursor != Some(i) {
                            this.history.cursor = Some(i);
                            cx.notify();
                        }
                    }),
                )
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    if this.data.summary.is_none() {
                        return;
                    }
                    let at = sample_at(event.position().x);
                    if this.history.pinned == Some(at) {
                        this.toggle_history(cx);
                    } else {
                        this.pin_sample(at);
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !hovered && this.history.cursor.take().is_some() {
                        cx.notify();
                    }
                }))
                .child(
                    canvas(
                        move |b, _, _| bounds.set(b),
                        |b, (), window, _| {
                            let mut guide = b;
                            guide.origin.y += guide.size.height * 0.5;
                            guide.size.height = px(1.);
                            window.paint_quad(gpui::fill(guide, hsla(GRID)));
                        },
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .child(layer(values, color, 0.35, 2.))
                .when_some(other, |d, v| d.child(layer(v, second(color), 0., 1.5)))
                .when(offset.is_some(), |d| {
                    d.child(
                        div()
                            .debug_selector(move || {
                                if page == Page::Cpu {
                                    "history cursor".to_owned()
                                } else {
                                    format!("cursor {}", page.label())
                                }
                            })
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(x))
                            .w(px(1.))
                            .bg(hsla(MUTED)),
                    )
                })
                .when_some(y, |d, y| {
                    d.child(
                        div()
                            .absolute()
                            .left(relative(x))
                            .top(relative(y))
                            .mt(px(-4.))
                            .ml(px(-4.))
                            .size(px(8.))
                            .rounded_full()
                            .bg(hsla(color))
                            .border_1()
                            .border_color(hsla(BG)),
                    )
                })
                .when(matches!(page, Page::Disks | Page::Network), |d| {
                    d.child(
                        kit::label(format::rate(max.into()).replace(".0 ", " "))
                            .absolute()
                            .right(px(5.))
                            .top(px(3.))
                            .px(px(3.))
                            .bg(alpha(BG, 0.78))
                            .rounded(px(2.))
                            .text_size(px(11.)),
                    )
                });
            tracks.push(
                div()
                    .flex_1()
                    .min_h_0()
                    .when(page != Page::Cpu, |d| {
                        d.border_t_1().border_color(hsla(LINE_SOFT))
                    })
                    .flex()
                    .items_center()
                    .child(title)
                    .child(
                        div()
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .py(px(if compact { 9. } else { 17. }))
                            .child(plot),
                    ),
            );
        }
        let step = self.range.seconds() / 2;
        let axis = div()
            .flex()
            .ml(px(label_width))
            .justify_between()
            .h(px(30.))
            .flex_none()
            .children((0..=2).rev().map(|i| {
                kit::label(if i == 0 {
                    if paused { "End".into() } else { "Now".into() }
                } else {
                    let t = i * step;
                    if t.is_multiple_of(60) {
                        format!("−{}m", t / 60)
                    } else if t >= 60 {
                        format!("−{}:{:02}", t / 60, t % 60)
                    } else {
                        format!("−{t}s")
                    }
                })
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(if window.viewport_size().width < px(700.) {
                16.
            } else {
                24.
            }))
            .children(tracks)
            .child(axis)
    }
}

fn reading_label(value: String, compact: bool) -> Div {
    let (number, unit) = if let Some(n) = value.strip_suffix('%') {
        (n, "%")
    } else {
        value.split_once(' ').unwrap_or((&value, ""))
    };
    div()
        .flex()
        .items_baseline()
        .gap(px(if unit == "%" { 2. } else { 6. }))
        .text_size(px(if compact { 23. } else { 31. }))
        .line_height(px(if compact { 28. } else { 38. }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(number.to_owned())
        .child(
            div()
                .text_color(hsla(TEXT_2))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(if compact { 14. } else { 17. }))
                .child(unit.to_owned()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Summary;
    #[test]
    fn ranking_matches_exact_ticks_and_survives_pause() {
        let mut h = HistoryView::default();
        let mut d = Data::default();
        for seq in (1..=300).filter(|i| *i != 280) {
            d.summary = Some(Summary {
                seq,
                tick_ms: 250,
                ..Default::default()
            });
            h.record(&d);
        }
        assert_eq!(h.samples.front().unwrap().0, 61);
        h.snapshot(&d);
        h.pinned = Some(20);
        assert!(h.recording().is_none());
        h.pinned = Some(19);
        assert!(h.recording().is_some());
        d.summary = Some(Summary {
            seq: 501,
            tick_ms: 1000,
            ..Default::default()
        });
        h.record(&d);
        assert!(h.recording().is_some());
        h.frozen = None;
        h.record(&d);
        assert_eq!(h.samples.len(), 1);
    }
}
