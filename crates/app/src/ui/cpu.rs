//! The CPU and GPU pages.

use super::kit::{
    self, DASH, Line, Scale, card, card_head, card_title, label, legend, page_head, tile, tiles,
};
use super::overview::cpu_subtitle;
use super::{Column, Kounter};
use crate::client::{THREAD_HISTORY_SECS, samples};
use crate::format;
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{Context, Div, FontWeight, IntoElement, ParentElement, Styled, div, px};

impl Kounter {
    pub(super) fn cpu_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let freq = s.and_then(|s| s.freq_mhz);
        let load = s.and_then(|s| s.load);
        kit::page()
            .child(page_head(
                "CPU",
                s.map(cpu_subtitle).unwrap_or_default(),
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(tiles([
                tile(
                    "Load",
                    s.map_or(DASH.to_owned(), |s| format!("{:.0}%", s.cpu)),
                    s.map(|s| format!("of {} threads", s.cpu_threads))
                        .unwrap_or_default(),
                ),
                tile(
                    "Clock",
                    freq.map_or(DASH.to_owned(), format::ghz),
                    s.and_then(|s| s.freq_max_mhz)
                        .map(|f| format!("fastest thread {}", format::ghz(f)))
                        .unwrap_or_default(),
                ),
                tile(
                    "Temperature",
                    s.and_then(|s| s.cpu_temp)
                        .map_or(DASH.to_owned(), |t| format!("{t:.0} °C")),
                    "",
                ),
                tile(
                    "Load average",
                    load.map_or(DASH.to_owned(), |[a, b, c]| {
                        format!("{a:.2}  {b:.2}  {c:.2}")
                    }),
                    "1, 5 and 15 minutes",
                ),
                tile(
                    "Up for",
                    s.and_then(|s| s.uptime)
                        .map_or(DASH.to_owned(), kit::uptime),
                    s.and_then(|s| s.processes)
                        .map(|p| format!("{p} processes running"))
                        .unwrap_or_default(),
                ),
            ]))
            .child(
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(card_head(
                        card_title("Load", "All threads together"),
                        legend(
                            accent(),
                            "Now",
                            s.map_or(DASH.to_owned(), |s| format!("{:.0}%", s.cpu)),
                        ),
                    ))
                    .child(kit::chart(
                        vec![Line::main(accent(), d.cpu.last(slots))],
                        slots,
                        Scale::Percent,
                        200.,
                    )),
            )
            .child(self.threads_card())
            .child(self.top_processes("Busiest processes", Column::Cpu, cx))
    }

    /// A small graph for each hardware thread.
    fn threads_card(&self) -> impl IntoElement {
        let d = &self.data;
        let slots = samples(THREAD_HISTORY_SECS, d.last_tick().unwrap_or(1000));
        let n = d.threads.len();
        let columns = match n {
            0..=8 => 4,
            9..=24 => 6,
            25..=64 => 8,
            _ => 12,
        };
        let cells: Vec<Div> = d
            .threads
            .iter()
            .enumerate()
            .map(|(i, &load)| {
                let history = d.thread_history.get(i).map(|h| h.last(slots));
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .bg(hsla(BG))
                    .border_1()
                    .border_color(hsla(INSET_LINE))
                    .rounded(CONTROL_RADIUS)
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .child(div().text_color(hsla(MUTED)).child(format!("Thread {i}")))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("{load:.0}%")),
                            ),
                    )
                    .child(kit::spark(
                        accent(),
                        history.unwrap_or_default(),
                        slots,
                        Scale::Percent,
                        30.,
                    ))
            })
            .collect();
        let mut rows = Vec::new();
        let mut cells = cells.into_iter().peekable();
        while cells.peek().is_some() {
            let row: Vec<Div> = cells.by_ref().take(columns).collect();
            let missing = columns - row.len();
            rows.push(
                div()
                    .flex()
                    .gap(px(8.))
                    .children(row)
                    .children((0..missing).map(|_| div().flex_1().flex_basis(px(0.)))),
            );
        }
        card()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(card_title(
                "Threads",
                "Each hardware thread over the last minute",
            ))
            .child(div().flex().flex_col().gap(px(8.)).children(rows))
            .when(n == 0, |d| d.child(label("Waiting for the collector…")))
    }

    pub(super) fn gpu_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let Some(g) = s.and_then(|s| s.gpu.as_ref()) else {
            return kit::page()
                .child(page_head("GPU", "", None))
                .child(card().child(kit::empty(if s.is_some() {
                    "The collector found no GPU it can read. It reads NVIDIA cards, through \
                     the driver's NVML library, for now."
                } else {
                    "Waiting for the collector…"
                })));
        };
        let vram = match (g.mem_used, g.mem_total) {
            (Some(used), Some(total)) if total > 0 => Some((used, total)),
            _ => None,
        };
        let vram_color = second(ACCENT_GPU);
        kit::page()
            .child(page_head(
                "GPU",
                format!("{} · read through {}", format::gpu_model(&g.name), g.source),
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(tiles([
                tile(
                    "Load",
                    format!("{:.0}%", g.load),
                    g.encoder
                        .map(|e| format!("video encoder {e:.0}%"))
                        .unwrap_or_default(),
                ),
                tile(
                    "Video memory",
                    vram.map_or(DASH.to_owned(), |(used, _)| format::bytes(used)),
                    vram.map(|(used, total)| {
                        format!(
                            "of {}, {:.0}%",
                            format::bytes(total),
                            kit::share(used, total) * 100.0
                        )
                    })
                    .unwrap_or_default(),
                ),
                tile(
                    "Temperature",
                    g.temp.map_or(DASH.to_owned(), |t| format!("{t:.0} °C")),
                    g.fan.map(|f| format!("fan at {f:.0}%")).unwrap_or_default(),
                ),
                tile(
                    "Power",
                    g.power.map_or(DASH.to_owned(), |p| format!("{p:.0} W")),
                    g.power_limit
                        .map(|l| format!("limit {l:.0} W"))
                        .unwrap_or_default(),
                ),
                tile(
                    "Clock",
                    g.clock_mhz
                        .map_or(DASH.to_owned(), |c| format!("{c:.0} MHz")),
                    "",
                ),
            ]))
            .child(
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(card_head(
                        card_title("Load and video memory", ""),
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(legend(ACCENT_GPU, "Load", format!("{:.0}%", g.load)))
                            .child(legend(
                                vram_color,
                                "Video memory",
                                vram.map_or(DASH.to_owned(), |(u, t)| {
                                    format!("{:.0}%", kit::share(u, t) * 100.0)
                                }),
                            )),
                    ))
                    .child(kit::chart(
                        vec![
                            Line::main(ACCENT_GPU, d.gpu.last(slots)),
                            Line::second(vram_color, d.gpu_mem.last(slots)),
                        ],
                        slots,
                        Scale::Percent,
                        200.,
                    )),
            )
            .child(self.top_processes("Processes using the GPU", Column::Gpu, cx))
    }
}
