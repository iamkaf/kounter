//! Small building blocks the pages share: cards, labels, tiles, meters and charts.

use crate::format;
use crate::graph::{self, Graph};
use crate::theme::*;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Div, FontFeatures, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    div, px, relative,
};
use std::sync::Arc;

pub const DASH: &str = "—";

pub fn mono() -> Div {
    div().font_family(MONO)
}

/// Tabular figures: digits all the same width, so numbers don't shift as they change. The
/// window uses them throughout.
pub fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// Proportional figures, for names: Inter's tabular set also widens the hyphen.
pub fn words() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 0)]))
}

pub fn card() -> Div {
    div().bg(hsla(SURFACE)).rounded(CARD_RADIUS)
}

pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(hsla(MUTED))
        .child(text.into())
}

pub fn card_title(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Div {
    let subtitle = subtitle.into();
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w_0()
        .font_features(words())
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(title.into()),
        )
        .when(!subtitle.is_empty(), |d| {
            d.child(label(subtitle).truncate())
        })
}

/// A card's top row: its title on the left, `right` (a legend, a control) on the right.
pub fn card_head(title: Div, right: impl IntoElement) -> Div {
    div()
        .flex()
        .justify_between()
        .items_start()
        .gap(px(16.))
        .child(title)
        .child(right)
}

/// The top of a page: its name, a line about what it shows, and `right`.
pub fn page_head(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    right: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .min_w_0()
                .font_features(words())
                .child(
                    div()
                        .text_size(px(25.))
                        .line_height(px(31.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(hsla(MUTED))
                        .truncate()
                        .child(subtitle.into()),
                ),
        )
        .children(right)
}

/// A page's column of cards.
pub fn page() -> Div {
    div().flex().flex_col().gap(GAP).p(PAGE_PADDING)
}

/// A reading: its name, the value, and a smaller note under it.
pub fn tile(
    name: &'static str,
    value: impl Into<SharedString>,
    note: impl Into<SharedString>,
) -> Div {
    let note = note.into();
    div()
        .flex_1()
        .flex_basis(px(0.))
        .min_w_0()
        .px(px(14.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(label(name))
        .child(
            div()
                .text_size(px(23.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(26.))
                .truncate()
                .child(value.into()),
        )
        .child(label(if note.is_empty() { " ".into() } else { note }).truncate())
}

/// A row of tiles that share the width.
pub fn tiles(tiles: impl IntoIterator<Item = Div>) -> Div {
    div()
        .border_y_1()
        .border_color(hsla(LINE))
        .flex()
        .py(px(4.))
        .children(
            tiles
                .into_iter()
                .enumerate()
                .map(|(i, t)| t.when(i > 0, |d| d.border_l_1().border_color(hsla(LINE)))),
        )
}

/// A thin horizontal bar, `frac` (0 to 1) of it filled.
pub fn meter(frac: f32, color: u32, height: f32) -> impl IntoElement + Styled {
    // One layout node per meter, even when the table shows hundreds of them.
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let radius = px(height / 2.);
            window.paint_quad(gpui::fill(bounds, hsla(TRACK)).corner_radii(radius));
            if frac > 0. {
                let mut bar = bounds;
                bar.size.width *= frac.min(1.);
                window.paint_quad(gpui::fill(bar, hsla(color)).corner_radii(radius));
            }
        },
    )
    .h(px(height))
    .w_full()
}

pub fn paint_grid(bounds: gpui::Bounds<gpui::Pixels>, window: &mut gpui::Window) {
    for i in 0..=6 {
        let mut line = bounds;
        line.origin.x += line.size.width * (i as f32 / 6.);
        line.size.width = px(1.);
        window.paint_quad(gpui::fill(line, hsla(GRID)));
    }
    for f in [0., 0.5, 1.] {
        let mut line = bounds;
        line.origin.y += line.size.height * f;
        line.size.height = px(1.);
        window.paint_quad(gpui::fill(line, hsla(GRID)));
    }
}

/// A bar split into parts, each `(share, color)`; whatever the shares leave is track.
pub fn stacked(parts: &[(f32, gpui::Hsla)], height: f32) -> Div {
    div()
        .h(px(height))
        .w_full()
        .flex()
        .gap(px(2.))
        .rounded(px(5.))
        .overflow_hidden()
        .bg(hsla(TRACK))
        .children(
            parts
                .iter()
                .filter(|(share, _)| *share > 0.0)
                .map(|&(share, color)| div().h_full().w(relative(share.clamp(0.0, 1.0))).bg(color)),
        )
}

/// A colored dot, a name and a value: one entry of a chart's legend.
pub fn legend(color: u32, name: &'static str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .child(div().size(px(8.)).rounded_full().bg(hsla(color)))
        .child(div().text_color(hsla(MUTED)).child(name))
        .child(div().font_weight(FontWeight::MEDIUM).child(value.into()))
}

/// What a chart's vertical axis counts.
#[derive(Clone, Copy, PartialEq)]
pub enum Scale {
    /// 0 to 100%.
    Percent,
    /// Bytes per second, from 0 to a round number above the highest value shown, never
    /// below the given floor.
    Rate(f32),
}

/// One line of a chart.
pub struct Line {
    pub color: u32,
    pub values: Vec<f32>,
    /// Shade the area under it (the chart's main line).
    pub fill: bool,
}

impl Line {
    pub fn main(color: u32, values: Vec<f32>) -> Self {
        Self {
            color,
            values,
            fill: true,
        }
    }

    pub fn second(color: u32, values: Vec<f32>) -> Self {
        Self {
            color,
            values,
            fill: false,
        }
    }
}

/// Lines across `slots` samples (the last `seconds`) on a shared scale, with the value axis
/// labelled in a gutter on the left so no label ever covers a line, and the time below.
/// Moving the pointer across it reads every line at that instant.
#[allow(clippy::too_many_arguments)]
pub fn chart(
    id: &'static str,
    lines: Vec<Line>,
    slots: usize,
    seconds: u32,
    scale: Scale,
    height: f32,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Div {
    use gpui::{InteractiveElement as _, StatefulInteractiveElement as _};
    use std::cell::Cell;
    use std::rc::Rc;
    let slots = slots.max(2);
    let max = match scale {
        Scale::Percent => 100.0,
        Scale::Rate(floor) => graph::nice_max(
            lines.iter().flat_map(|l| {
                l.values[l.values.len().saturating_sub(slots)..]
                    .iter()
                    .copied()
            }),
            floor,
        ),
    };
    let tick = |v: f32| match scale {
        Scale::Percent => format!("{v:.0}%"),
        Scale::Rate(_) if v == 0.0 => "0".to_owned(),
        // Axis values are round: "15 MiB/s", not "15.0 MiB/s".
        Scale::Rate(_) => format::rate(f64::from(v)).replace(".0 ", " "),
    };
    // Each label centered on its grid line: the top one, the middle one and the baseline.
    let at = |text: String| {
        div()
            .absolute()
            .right(px(10.))
            .h(px(14.))
            .mt(px(-7.))
            .whitespace_nowrap()
            .child(text)
    };
    let gutter = if scale == Scale::Percent { 46. } else { 72. };
    let axis = div()
        .relative()
        .w(px(gutter))
        .flex_none()
        .h_full()
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(hsla(MUTED))
        .child(at(tick(max)).top_0())
        .child(at(tick(max / 2.0)).top(relative(0.5)))
        .child(at(tick(0.0)).top(relative(1.0)));

    // Where the pointer is across the plot, 0 (oldest) to 1 (now).
    let hover = window.use_keyed_state(id, cx, |_, _| None::<f32>);
    let at_frac = *hover.read(cx);
    let bounds = Rc::new(Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
    let seen = bounds.clone();
    let moved = hover.clone();
    let mut plot = div()
        .id(id)
        .debug_selector(move || format!("chart {id}"))
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .cursor_crosshair()
        .child(
            gpui::canvas(
                move |b, _, _| seen.set(b),
                |b, (), window, _| paint_grid(b, window),
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .on_mouse_move(move |e: &gpui::MouseMoveEvent, _, cx| {
            let b = bounds.get();
            let frac = b.contains(&e.position).then(|| {
                (f32::from(e.position.x - b.left()) / f32::from(b.size.width).max(1.)).clamp(0., 1.)
            });
            moved.update(cx, |h, cx| {
                if *h != frac {
                    *h = frac;
                    cx.notify();
                }
            });
        })
        .on_hover(move |&inside, _, cx| {
            if !inside {
                hover.update(cx, |h, cx| {
                    if h.take().is_some() {
                        cx.notify();
                    }
                });
            }
        });
    // What the read-out says, before the lines move into their graphs.
    let readout = at_frac.map(|frac| {
        let offset = ((1. - frac) * (slots - 1) as f32).round() as usize;
        let ago = offset as u64 * u64::from(seconds) / (slots as u64 - 1);
        let values: Vec<(u32, String)> = lines
            .iter()
            .filter_map(|l| {
                let v = *l.values.iter().rev().nth(offset)?;
                Some((
                    l.color,
                    match scale {
                        Scale::Percent => format!("{v:.0}%"),
                        Scale::Rate(_) => format::rate(f64::from(v)),
                    },
                ))
            })
            .collect();
        let x = (slots - 1 - offset) as f32 / (slots - 1) as f32;
        (x, format::ago(ago), values)
    });
    // The second lines first, so the main one is drawn over them.
    let (main, rest): (Vec<Line>, Vec<Line>) = lines.into_iter().partition(|l| l.fill);
    for line in rest.into_iter().chain(main) {
        let g = Graph::new(hsla(line.color))
            .max(max)
            .line_width(if line.fill { 2.0 } else { 1.5 })
            .fill(if line.fill { 0.22 } else { 0.0 });
        plot = plot.child(
            div()
                .absolute()
                .inset_0()
                .child(g.render(line.values, slots)),
        );
    }
    if let Some((x, when, values)) = readout {
        plot = plot
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(x))
                    .w(px(1.))
                    .bg(hsla(MUTED)),
            )
            .child(
                div()
                    .debug_selector(|| "chart readout".into())
                    .absolute()
                    .top(px(4.))
                    .map(|d| {
                        // On the side away from the pointer.
                        if x > 0.5 {
                            d.left(px(6.))
                        } else {
                            d.right(px(6.))
                        }
                    })
                    .flex()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(CONTROL_RADIUS)
                    .bg(hsla(SURFACE_2))
                    .border_1()
                    .border_color(hsla(LINE))
                    .text_size(px(12.))
                    .whitespace_nowrap()
                    .child(div().text_color(hsla(MUTED)).child(when))
                    .children(
                        values
                            .into_iter()
                            .map(|(color, v)| div().text_color(hsla(color)).child(v)),
                    ),
            );
    }
    let times = div()
        .flex()
        .ml(px(gutter))
        .justify_between()
        .h(px(18.))
        .items_end()
        .text_size(px(11.))
        .text_color(hsla(MUTED))
        .children([
            format::ago(u64::from(seconds)),
            format::ago(u64::from(seconds / 2)),
            format::ago(0),
        ]);
    div()
        .flex()
        .flex_col()
        .child(div().h(px(height)).flex().child(axis).child(plot))
        .child(times)
}

/// A small line for a reading that stays far from zero (a temperature, a fan): scaled to the
/// values shown, at least `span` tall, with no shading under it.
pub fn trend(color: u32, values: Vec<f32>, slots: usize, span: f32, height: f32) -> Div {
    let shown = &values[values.len().saturating_sub(slots)..];
    let lo = shown.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = shown.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let (lo, hi) = if lo.is_finite() && hi.is_finite() {
        let mid = (lo + hi) / 2.0;
        let half = ((hi - lo) / 2.0).max(span / 2.0) * 1.2;
        ((mid - half).max(0.0), mid + half)
    } else {
        (0.0, span)
    };
    div().h(px(height)).w_full().child(
        Graph::new(hsla(color))
            .span(lo, hi)
            .line_width(1.5)
            .render(values, slots),
    )
}

/// A small graph without an axis, for a row or a tile.
pub fn spark(color: u32, values: Vec<f32>, slots: usize, scale: Scale, height: f32) -> Div {
    let g = Graph::new(hsla(color)).fill(0.18);
    let g = match scale {
        Scale::Percent => g,
        Scale::Rate(floor) => g.auto_scale(floor),
    };
    div().h(px(height)).w_full().child(g.render(values, slots))
}

/// Two lines on one auto scale, without an axis: `a` shaded, `b` thinner over it.
pub fn duo(a: (u32, Vec<f32>), b: (u32, Vec<f32>), slots: usize, floor: f32, height: f32) -> Div {
    let max = graph::nice_max(
        [&a.1, &b.1]
            .into_iter()
            .flat_map(|v| v.iter().rev().take(slots).copied()),
        floor,
    );
    div()
        .relative()
        .h(px(height))
        .w_full()
        .child(
            div().absolute().inset_0().child(
                Graph::new(hsla(b.0))
                    .max(max)
                    .line_width(1.25)
                    .render(b.1, slots),
            ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .child(Graph::new(hsla(a.0)).max(max).fill(0.18).render(a.1, slots)),
        )
}

/// Cards in two columns, each card going to the shorter one; `weight` is a card's rough height.
pub fn two_columns(mut cards: Vec<(usize, Div)>, window: &gpui::Window) -> Div {
    if super::content_width(window) < px(880.) {
        return div()
            .flex()
            .flex_col()
            .gap(GAP)
            .children(cards.into_iter().map(|(_, c)| c));
    }
    // One card alone takes the whole width rather than leaving half of it empty.
    if cards.len() == 1
        && let Some((_, card)) = cards.pop()
    {
        return div().flex().flex_col().child(card);
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    let (mut lh, mut rh) = (0, 0);
    for (weight, card) in cards {
        if lh <= rh {
            lh += weight;
            left.push(card);
        } else {
            rh += weight;
            right.push(card);
        }
    }
    let column = |cards: Vec<Div>| {
        div()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(GAP)
            .children(cards)
    };
    div()
        .flex()
        .items_start()
        .gap(GAP)
        .child(column(left))
        .child(column(right))
}

/// A message in place of a card's contents.
pub fn empty(text: impl Into<SharedString>) -> Div {
    label(text)
        .w_full()
        .min_w_0()
        .px(px(20.))
        .py(px(24.))
        .text_center()
        .whitespace_normal()
}

/// `part` of `whole` as 0 to 1.
pub fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
    }
}

/// A duration in seconds as people say it: `3 d 4 h`, `5 h 12 min`, `42 min`.
pub fn uptime(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        _ => format!("{d} d {h} h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptimes() {
        assert_eq!(uptime(59), "0 min");
        assert_eq!(uptime(3 * 3600 + 120), "3 h 2 min");
        assert_eq!(uptime(2 * 86_400 + 5 * 3600 + 7), "2 d 5 h");
    }

    #[test]
    fn shares() {
        assert_eq!(share(1, 0), 0.0);
        assert_eq!(share(1, 4), 0.25);
        assert_eq!(share(9, 4), 1.0);
    }
}
