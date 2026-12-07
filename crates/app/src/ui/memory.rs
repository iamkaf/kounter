//! The Memory page.

use super::kit::{self, DASH, Line, Scale, card, card_head, card_title, label, legend, page_head};
use super::{Column, Kounter};
use crate::format;
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{Context, Div, FontWeight, IntoElement, ParentElement, Styled, div, px};

impl Kounter {
    pub(super) fn memory_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = d.summary.as_ref();
        let slots = self.range_slots();
        let swap_color = second(ACCENT_MEMORY);
        let subtitle = s
            .map(|s| {
                if s.swap_total > 0 {
                    format!(
                        "{} installed · {} of swap",
                        format::bytes(s.mem_total),
                        format::bytes(s.swap_total)
                    )
                } else {
                    format!("{} installed · no swap", format::bytes(s.mem_total))
                }
            })
            .unwrap_or_default();
        kit::page()
            .child(page_head(
                "Memory",
                subtitle,
                Some(self.range_picker(cx).into_any_element()),
            ))
            .child(self.memory_breakdown())
            .child(
                card()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(card_head(
                        card_title("In use", "Memory programs hold, as a share of all of it"),
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(legend(
                                ACCENT_MEMORY,
                                "Memory",
                                s.map_or(DASH.to_owned(), |s| format!("{:.0}%", s.mem_percent())),
                            ))
                            .when(s.is_some_and(|s| s.swap_total > 0), |d| {
                                d.child(legend(
                                    swap_color,
                                    "Swap",
                                    s.map_or(DASH.to_owned(), |s| {
                                        format!("{:.0}%", s.swap_percent())
                                    }),
                                ))
                            }),
                    ))
                    .child(kit::chart(
                        vec![
                            Line::main(ACCENT_MEMORY, d.mem.last(slots)),
                            Line::second(swap_color, d.swap.last(slots)),
                        ],
                        slots,
                        Scale::Percent,
                        200.,
                    )),
            )
            .child(self.top_processes("Largest processes", Column::Memory, cx))
    }

    /// Where the memory is now: used, cache, free, and swap.
    fn memory_breakdown(&self) -> impl IntoElement {
        let Some(s) = self.data.summary.as_ref() else {
            return card().child(kit::empty("Waiting for the collector…"));
        };
        let cache = s.mem_cache();
        let cache_color = alpha(ACCENT_MEMORY, 0.38);
        let part =
            |color: gpui::Hsla, name: &'static str, bytes: Option<u64>, note: &'static str| {
                div()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(10.)).rounded(px(3.)).bg(color))
                            .child(label(name)),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(bytes.map_or(DASH.to_owned(), format::bytes)),
                    )
                    .child(label(note))
            };
        let mut parts = vec![(kit::share(s.mem_used, s.mem_total), hsla(ACCENT_MEMORY))];
        if let Some(cache) = cache {
            parts.push((kit::share(cache, s.mem_total), cache_color));
        }
        let swap: Div = if s.swap_total > 0 {
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(label("Swap").w(px(48.)).flex_none())
                .child(kit::meter(
                    kit::share(s.swap_used, s.swap_total),
                    second(ACCENT_MEMORY),
                    6.,
                ))
                .child(div().flex_none().text_size(px(13.)).child(format!(
                    "{} of {}",
                    format::bytes(s.swap_used),
                    format::bytes(s.swap_total)
                )))
        } else {
            label("No swap is set up.")
        };
        card()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .child(part(
                        hsla(ACCENT_MEMORY),
                        "Used",
                        Some(s.mem_used),
                        "held by programs and the kernel",
                    ))
                    .child(part(
                        cache_color,
                        "Cache",
                        cache,
                        "files kept at hand, given back when needed",
                    ))
                    .child(part(
                        hsla(TRACK),
                        "Free",
                        s.mem_free,
                        "not used for anything",
                    )),
            )
            .child(kit::stacked(&parts, 12.))
            .child(swap)
    }
}
