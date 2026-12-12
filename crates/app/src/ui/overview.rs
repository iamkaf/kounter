//! Overview puts the CPU and GPU histories on the same scale and time range.

use super::kit::{self, DASH, Line, Scale, card, label};
use super::{Column, Kounter, Page};
use crate::client::{Gpu, Series, Summary};
use crate::format;
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled, div, px,
};
use gpui_component::{Icon, IconName, Sizable as _};

impl Kounter {
    pub(super) fn overview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let mut subtitle = Vec::new();
        if let Some(seconds) = s.and_then(|s| s.uptime) {
            subtitle.push(format!("Up for {}", kit::uptime(seconds)));
        }
        if let Some(count) = s.and_then(|s| s.processes) {
            subtitle.push(format!("{count} processes"));
        }
        if let Some(count) = s.and_then(|s| s.threads) {
            subtitle.push(format!("{} threads", format::grouped(count.into())));
        }

        let cpu = self
            .panel(Page::Cpu, cx)
            .flex_grow(1.25)
            .child(metric_head(
                Page::Cpu,
                accent(),
                s.map(|s| s.cpu),
                s.map(cpu_subtitle).unwrap_or_default(),
            ))
            .child(kit::chart(
                vec![Line::main(accent(), d.cpu.last(slots))],
                slots,
                Scale::Percent,
                118.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label("Load by thread (%)"))
                    .child(heat_grid(&d.threads)),
            );
        let processors =
            div()
                .flex()
                .gap(GAP)
                .child(cpu)
                .when_some(s.and_then(|s| s.gpu.as_ref()), |row, g| {
                    let mut model = format::gpu_model(&g.name);
                    if let Some(t) = g.temp {
                        model.push_str(&format!(" · {t:.0} °C"));
                    }
                    if !g.source.is_empty() {
                        model.push_str(&format!(" · {}", g.source));
                    }
                    row.child(
                        self.panel(Page::Gpu, cx)
                            .child(metric_head(Page::Gpu, ACCENT_GPU, Some(g.load), model))
                            .child(kit::chart(
                                vec![Line::main(ACCENT_GPU, d.gpu.last(slots))],
                                slots,
                                Scale::Percent,
                                118.,
                            ))
                            .child(gpu_readings(g)),
                    )
                });

        let memory = self
            .panel(Page::Memory, cx)
            .child(summary_head(
                Page::Memory,
                ACCENT_MEMORY,
                s.map(|s| format!("{} GiB", format::gib(s.mem_used))),
            ))
            .child(kit::spark(
                ACCENT_MEMORY,
                d.mem.last(slots),
                slots,
                Scale::Percent,
                38.,
            ))
            .child(
                label(
                    s.map(|s| {
                        let total = format::bytes(s.mem_total);
                        if s.swap_total > 0 {
                            format!("{total} total  ·  {} swap used", format::bytes(s.swap_used))
                        } else {
                            format!("{total} total")
                        }
                    })
                    .unwrap_or_default(),
                )
                .truncate(),
            );
        let mut transfer =
            |page,
             color,
             floor,
             (first, rate, history): (&str, Option<f64>, &Series),
             (other, rate2, history2): (&str, Option<f64>, &Series)| {
                self.panel(page, cx)
                    .child(summary_head(page, color, rate.map(format::rate)))
                    .child(kit::duo(
                        (color, history.last(slots)),
                        (second(color), history2.last(slots)),
                        slots,
                        floor,
                        38.,
                    ))
                    .child(
                        label(format!(
                            "{first}  ·  {} {other}",
                            rate2.map_or(DASH.to_owned(), format::rate)
                        ))
                        .truncate(),
                    )
            };
        let disk = transfer(
            Page::Disks,
            ACCENT_DISK,
            100_000.,
            ("Read", s.and_then(|s| s.disk_read), &d.disk_read),
            ("write", s.and_then(|s| s.disk_write), &d.disk_write),
        );
        let network = transfer(
            Page::Network,
            ACCENT_NETWORK,
            16_000.,
            ("Download", s.and_then(|s| s.net_down), &d.net_down),
            ("upload", s.and_then(|s| s.net_up), &d.net_up),
        );
        kit::page()
            .child(kit::page_head(
                "Overview",
                subtitle.join("  ·  "),
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(processors)
            .child(
                div()
                    .flex()
                    .gap(GAP)
                    .child(memory)
                    .child(disk)
                    .child(network),
            )
            .child(self.top_processes("Top processes", Column::Cpu, cx))
    }

    fn panel(&self, page: Page, cx: &mut Context<Self>) -> Stateful<Div> {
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
            .gap(px(if matches!(page, Page::Cpu | Page::Gpu) {
                18.
            } else {
                10.
            }))
            .p(px(16.))
            .cursor_pointer()
            .hover(|s| s.border_color(hsla(MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| this.go(page, window, cx)))
    }
}

fn metric_name(page: Page, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            Icon::new(page.icon())
                .with_size(px(18.))
                .text_color(hsla(color)),
        )
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(page.label()),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .with_size(px(13.))
                .text_color(hsla(MUTED)),
        )
}

fn metric_head(page: Page, color: u32, load: Option<f64>, model: String) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w_0()
                .child(metric_name(page, color))
                .child(label(model).font_features(kit::words()).truncate()),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(hsla(color))
                .child(load.map_or(DASH.to_owned(), |v| format!("{v:.0}%"))),
        )
}

fn summary_head(page: Page, color: u32, value: Option<String>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(metric_name(page, color))
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value.unwrap_or_else(|| DASH.to_owned())),
        )
}

fn gpu_readings(g: &Gpu) -> Div {
    let vram = g.mem_used.zip(g.mem_total).filter(|(_, total)| *total > 0);
    let memory = vram.map_or(DASH.to_owned(), |(used, total)| {
        format!("{} of {}", format::gib(used), format::bytes(total))
    });
    let power = g.power.map(|p| match g.power_limit {
        Some(limit) => format!("{p:.0} / {limit:.0} W"),
        None => format!("{p:.0} W"),
    });
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .justify_between()
                .child(label("Video memory"))
                .child(label(memory).text_color(hsla(TEXT))),
        )
        .child(kit::meter(
            vram.map_or(0., |(u, t)| kit::share(u, t)),
            ACCENT_GPU,
            5.,
        ))
        .child(
            div()
                .flex()
                .justify_between()
                .child(reading("Clock", g.clock_mhz.map(|v| format!("{v:.0} MHz"))))
                .child(reading("Power", power))
                .child(reading("Fan", g.fan.map(|v| format!("{v:.0}%"))))
                .child(reading("Encoder", g.encoder.map(|v| format!("{v:.0}%")))),
        )
}

fn reading(name: &'static str, value: Option<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(label(name))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(value.unwrap_or_else(|| DASH.to_owned())),
        )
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
                        .h(px(23.))
                        .rounded(px(3.))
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
