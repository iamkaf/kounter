//! The CPU and GPU pages.

use super::Kounter;
use super::kit::{
    self, DASH, Line, Scale, card, card_head, card_title, label, legend, page_head, tile, tiles,
};
use crate::client::Summary;
use crate::client::{THREAD_HISTORY_SECS, samples};
use crate::format;
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{Context, Div, FontWeight, IntoElement, ParentElement, Styled, div, px};

impl Kounter {
    pub(super) fn cpu_page(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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
                    "Clock",
                    freq.map_or(DASH.to_owned(), format::ghz),
                    s.and_then(|s| s.freq_max_mhz)
                        .map(|f| format!("Peak {}", format::ghz(f)))
                        .unwrap_or_default(),
                ),
                tile(
                    "Temperature",
                    s.and_then(|s| s.cpu_temp)
                        .map_or(DASH.to_owned(), |t| format!("{t:.0} °C")),
                    "",
                ),
                tile(
                    "1 min load average",
                    load.map_or(DASH.to_owned(), |[a, _, _]| format!("{a:.2}")),
                    load.map(|[_, b, c]| format!("5m {b:.2} · 15m {c:.2}"))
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
                        card_title("CPU usage", ""),
                        legend(
                            accent(),
                            "Now",
                            s.map_or(DASH.to_owned(), |s| format!("{:.0}%", s.cpu)),
                        ),
                    ))
                    .child(kit::chart(
                        "cpu",
                        vec![Line::main(accent(), d.cpu.last(slots))],
                        slots,
                        self.range.seconds(),
                        Scale::Percent,
                        156.,
                        window,
                        cx,
                    )),
            )
            .child(self.threads_card(window))
    }

    /// A small graph for each hardware thread.
    fn threads_card(&self, window: &gpui::Window) -> impl IntoElement {
        let d = &self.data;
        let slots = samples(THREAD_HISTORY_SECS, d.last_tick().unwrap_or(1000));
        let n = d.threads.len();
        let columns = match n {
            _ if window.viewport_size().width < px(1050.) => 4,
            0..=8 => 4,
            9..=24 => 6,
            _ => 8,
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
                    .px(px(6.))
                    .pt(px(8.))
                    .pb(px(6.))
                    .bg(alpha(
                        accent(),
                        0.025 + (load as f32 / 100.).clamp(0., 1.) * 0.12,
                    ))
                    .rounded(px(4.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .child(div().text_color(hsla(MUTED)).child(format!("CPU {i}")))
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
                        28.,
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
            .child(card_title("Threads", "Last 60 seconds"))
            .child(div().flex().flex_col().gap(px(8.)).children(rows))
            .when(n == 0, |d| d.child(label("Waiting for the collector…")))
    }

    pub(super) fn gpu_page(
        &self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let Some(g) = s.and_then(|s| s.gpu.as_ref()) else {
            return kit::page()
                .child(page_head("GPU", "", None))
                .child(card().child(kit::empty(if s.is_some() {
                    "No supported GPU found"
                } else {
                    "Waiting for the collector…"
                })));
        };
        let vram = match (g.mem_used, g.mem_total) {
            (Some(used), Some(total)) if total > 0 => Some((used, total)),
            _ => None,
        };
        let vram_color = ACCENT_MEMORY;
        kit::page()
            .child(page_head(
                "GPU",
                format!("{} · {}", format::gpu_model(&g.name), g.source),
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(tiles([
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
                    g.encoder
                        .map(|e| format!("Encoder {e:.0}%"))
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
                        card_title("GPU usage", ""),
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
                        "gpu",
                        vec![
                            Line::main(ACCENT_GPU, d.gpu.last(slots)),
                            Line::second(vram_color, d.gpu_mem.last(slots)),
                        ],
                        slots,
                        self.range.seconds(),
                        Scale::Percent,
                        200.,
                        window,
                        cx,
                    )),
            )
            .when_some(vram, |p, (used, total)| {
                p.child(
                    card()
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(card_head(
                            card_title("Video memory", ""),
                            label(format!(
                                "{} used of {}",
                                format::bytes(used),
                                format::bytes(total)
                            )),
                        ))
                        .child(kit::meter(kit::share(used, total), vram_color, 10.)),
                )
            })
    }
}

fn cpu_subtitle(s: &Summary) -> String {
    let mut parts = Vec::with_capacity(2);
    if let Some(model) = &s.cpu_model {
        parts.push(format::cpu_model(model));
    }
    match s.cpu_cores {
        Some(cores) => parts.push(format!("{cores} cores, {} threads", s.cpu_threads)),
        None => parts.push(format!("{} threads", s.cpu_threads)),
    }
    parts.join(" · ")
}
