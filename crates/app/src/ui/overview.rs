//! The Overview: a card per metric, the CPU and GPU in more detail, and the busiest processes.

use super::kit::{self, DASH, Line, Scale, card, card_head, card_title, label};
use super::{Column, Kounter, Page};
use crate::client::{self, Summary};
use crate::format;
use crate::graph;
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, div, px,
};
use gpui_component::{Icon, Sizable as _};

/// A summary card: what it is, a large value with its unit, a side note, and a sparkline.
struct Stat {
    page: Page,
    color: u32,
    value: String,
    unit: String,
    note: String,
    graph: Option<(Vec<f32>, Scale)>,
    empty: &'static str,
}

impl Kounter {
    fn stat(&self, stat: Stat, slots: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = stat.page;
        card()
            .id(SharedString::from(format!("stat {}", page.label())))
            .role(gpui::Role::Button)
            .aria_label(page.label())
            .debug_selector(move || format!("stat {}", page.label()))
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pt(px(14.))
            .px(px(16.))
            .pb(px(12.))
            .cursor_pointer()
            .hover(|s| s.border_color(hsla(KBD_LINE)))
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Icon::new(page.icon())
                            .with_size(px(14.))
                            .text_color(hsla(stat.color)),
                    )
                    .child(label(page.label()).flex_1())
                    .child(label(stat.note).truncate()),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(36.))
                            .child(stat.value),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(hsla(MUTED))
                            .child(stat.unit),
                    ),
            )
            .child(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .map(|d| match stat.graph {
                        Some((values, scale)) => {
                            d.child(kit::spark(stat.color, values, slots, scale, 34.))
                        }
                        None => d.child(label(stat.empty)),
                    }),
            )
    }

    pub(super) fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let spark = d.samples(60);
        let cpu = Stat {
            page: Page::Cpu,
            color: accent(),
            value: s.map_or(DASH.to_owned(), |s| format!("{:.0}", s.cpu)),
            unit: "%".to_owned(),
            note: s
                .and_then(|s| s.freq_max_mhz)
                .map(format::ghz)
                .unwrap_or_default(),
            graph: Some((d.cpu.last(spark), Scale::Percent)),
            empty: "",
        };
        let memory = Stat {
            page: Page::Memory,
            color: ACCENT_MEMORY,
            value: s.map_or(DASH.to_owned(), |s| {
                format!("{:.1}", s.mem_used as f64 / (1u64 << 30) as f64)
            }),
            unit: s
                .map(|s| format!("of {}", format::bytes(s.mem_total)))
                .unwrap_or_default(),
            note: s
                .filter(|s| s.swap_total > 0)
                .map(|s| format!("swap {}", format::bytes(s.swap_used)))
                .unwrap_or_default(),
            graph: Some((d.mem.last(spark), Scale::Percent)),
            empty: "",
        };
        let g = s.and_then(|s| s.gpu.as_ref());
        let gpu = Stat {
            page: Page::Gpu,
            color: ACCENT_GPU,
            value: g.map_or(DASH.to_owned(), |g| format!("{:.0}", g.load)),
            unit: if g.is_some() {
                "%".to_owned()
            } else {
                String::new()
            },
            note: g
                .and_then(|g| g.temp)
                .map(|t| format!("{t:.0} °C"))
                .unwrap_or_default(),
            graph: g.map(|_| (d.gpu.last(spark), Scale::Percent)),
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
            page: Page::Network,
            color: ACCENT_NETWORK,
            value: down,
            unit: if down_unit.is_empty() {
                String::new()
            } else {
                format!("{down_unit} down")
            },
            note: s
                .and_then(|s| s.net_up)
                .map(|up| format!("{} up", format::rate(up)))
                .unwrap_or_default(),
            graph: Some((d.net_down.last(spark), Scale::Rate(16_000.0))),
            empty: "",
        };
        let stats = [cpu, memory, gpu, network].map(|stat| self.stat(stat, spark, cx));
        kit::page()
            .child(div().flex().gap(GAP).children(stats))
            .child(
                div()
                    .flex()
                    .gap(GAP)
                    .child(self.cpu_card(cx))
                    .child(gpu_card(s.and_then(|s| s.gpu.as_ref()), s)),
            )
            .child(self.top_processes("Top processes", Column::Cpu, cx))
    }

    fn cpu_card(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = self.data.summary.as_ref();
        let slots = self.range_slots();
        card()
            .flex_grow(2.)
            .flex_shrink(1.)
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .child(card_head(
                card_title("CPU", s.map(cpu_subtitle).unwrap_or_default()),
                self.range_picker(cx),
            ))
            .child(kit::chart(
                vec![Line::main(accent(), self.data.cpu.last(slots))],
                slots,
                Scale::Percent,
                128.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("Each thread, now"))
                    .child(heat_grid(&self.data.threads)),
            )
    }
}

pub(super) fn cpu_subtitle(s: &Summary) -> String {
    let mut parts = Vec::with_capacity(4);
    if let Some(model) = &s.cpu_model {
        parts.push(format::cpu_model(model));
    }
    match s.cpu_cores {
        Some(cores) => parts.push(format!("{cores} cores, {} threads", s.cpu_threads)),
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

/// One tile per hardware thread, shaded by load.
pub(super) fn heat_grid(loads: &[f64]) -> impl IntoElement {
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
                    let a = 0.08 + (load / 100.0).clamp(0.0, 1.0) as f32 * 0.87;
                    div()
                        .flex_1()
                        .h(px(26.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(alpha(accent(), a))
                        .text_color(hsla(if a > 0.55 { BG } else { TEXT_2 }))
                        .child(format!("{load:.0}"))
                }))
                // Keep a short last row's tiles the same width as the others.
                .children((chunk.len()..columns).map(|_| div().flex_1()))
        }))
}

fn gpu_card(g: Option<&client::Gpu>, s: Option<&Summary>) -> impl IntoElement {
    let card = card()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(0.))
        .min_w(px(300.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(16.));
    let Some(g) = g else {
        return card.child(card_title("GPU", "")).child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(label(if s.is_some() {
                    "No GPU the collector can read (NVIDIA cards only, for now)"
                } else {
                    ""
                })),
        );
    };
    let vram = match (g.mem_used, g.mem_total) {
        (Some(used), Some(total)) if total > 0 => Some((used, total)),
        _ => None,
    };
    let row = |name: &'static str, value: String| {
        div()
            .flex()
            .gap(px(12.))
            .text_size(px(13.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(hsla(MUTED))
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(value),
            )
    };
    let reading = |name: &'static str, value: Option<String>| {
        div()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(label(name))
            .child(
                div()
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
            .gap(px(20.))
            .child(
                div()
                    .relative()
                    .size(px(92.))
                    .flex_none()
                    .child(graph::ring(
                        (g.load / 100.0) as f32,
                        8.0,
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
                                div()
                                    .text_size(px(22.))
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
                        "Video memory",
                        vram.map_or(DASH.to_owned(), |(used, total)| {
                            format!("{} of {}", format::gib(used), format::bytes(total))
                        }),
                    ))
                    .child(kit::meter(
                        vram.map_or(0.0, |(used, total)| kit::share(used, total)),
                        ACCENT_GPU,
                        6.,
                    ))
                    .child(row(
                        "Video encoder",
                        g.encoder.map_or(DASH.to_owned(), |e| format!("{e:.0}%")),
                    )),
            ),
    )
    .child(div().h(px(1.)).bg(hsla(LINE_SOFT)))
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(reading("Temperature", g.temp.map(|t| format!("{t:.0} °C"))))
                    .child(reading("Power", power)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(reading("Clock", g.clock_mhz.map(|c| format!("{c:.0} MHz"))))
                    .child(reading("Fan", g.fan.map(|f| format!("{f:.0}%")))),
            ),
    )
}
