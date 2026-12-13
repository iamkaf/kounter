//! Line graphs painted as one path each, straight from a slice of samples: no element per
//! point, and nothing kept between frames.

use gpui::{
    App, Bounds, Hsla, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    StrokeOptions, Styled, Window, canvas, fill, point, px, size,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// The collector's sequence number of the newest sample being drawn. Zoomed-out graphs group
/// samples into buckets by this absolute position, so a bucket keeps the same samples as the
/// line scrolls and the line doesn't shimmer from one tick to the next.
static NEWEST: AtomicU64 = AtomicU64::new(0);

/// Set the sequence number of the newest sample that graphs created from now on end with.
pub fn set_newest(seq: u64) {
    NEWEST.store(seq, Ordering::Relaxed);
}

#[derive(Clone, Copy)]
pub struct Graph {
    pub color: Hsla,
    pub line_width: Pixels,
    /// Opacity of the area under the line; 0 for none.
    pub fill: f32,
    /// Horizontal lines at 25, 50 and 75% of the height.
    pub grid: Option<Hsla>,
    /// The value at the top edge. `None` scales to the largest value shown.
    pub max: Option<f32>,
    /// The value at the bottom edge.
    pub min: f32,
    /// The smallest top edge when scaling, so a quiet line stays near the bottom.
    pub min_max: f32,
    /// The sequence number of the last value; see [`set_newest`].
    pub newest: u64,
}

impl Graph {
    pub fn new(color: Hsla) -> Self {
        Self {
            color,
            line_width: px(1.5),
            fill: 0.0,
            grid: None,
            max: Some(100.0),
            min: 0.0,
            min_max: 1.0,
            newest: NEWEST.load(Ordering::Relaxed),
        }
    }

    pub fn line_width(mut self, w: f32) -> Self {
        self.line_width = px(w);
        self
    }

    pub fn fill(mut self, opacity: f32) -> Self {
        self.fill = opacity;
        self
    }

    pub fn grid(mut self, color: Hsla) -> Self {
        self.grid = Some(color);
        self
    }

    /// Scale to the data, never below `min_max`.
    pub fn auto_scale(mut self, min_max: f32) -> Self {
        self.max = None;
        self.min_max = min_max;
        self
    }

    /// The value at the top edge.
    pub fn max(mut self, max: f32) -> Self {
        self.max = Some(max);
        self
    }

    /// Show `min` to `max` rather than from zero: for readings that never get near zero.
    pub fn span(mut self, min: f32, max: f32) -> Self {
        self.min = min;
        self.max = Some(max);
        self
    }

    /// An element that fills its parent and draws `values` (oldest first) across a span of
    /// `slots` samples, newest at the right edge. Fewer values than slots leave the left part
    /// empty.
    pub fn render(self, values: Vec<f32>, slots: usize) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _: &mut App| self.paint(bounds, &values, slots, window),
        )
        .size_full()
    }

    fn paint(&self, bounds: Bounds<Pixels>, values: &[f32], slots: usize, window: &mut Window) {
        if let Some(color) = self.grid {
            for frac in [0.25, 0.5, 0.75] {
                let y = (bounds.top() + bounds.size.height * frac).round();
                window.paint_quad(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.))),
                    color,
                ));
            }
        }
        let points = self.points(bounds, values, slots);
        if points.len() < 2 {
            return;
        }
        if self.fill > 0.0 {
            let mut area = PathBuilder::fill();
            area.move_to(point(points[0].x, bounds.bottom()));
            for &p in &points {
                area.line_to(p);
            }
            area.line_to(point(points[points.len() - 1].x, bounds.bottom()));
            area.close();
            if let Ok(path) = area.build() {
                window.paint_path(
                    path,
                    gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(self.color.opacity(self.fill), 0.),
                        gpui::linear_color_stop(self.color.opacity(0.02), 1.),
                    ),
                );
            }
        }
        let mut line =
            PathBuilder::stroke(self.line_width).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: self.line_width.into(),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            }));
        line.move_to(points[0]);
        for &p in &points[1..] {
            line.line_to(p);
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, self.color);
        }
    }

    /// Keep extrema in time order when zoomed out. A one-tick spike must stay
    /// visible even when several seconds share a pixel. Buckets start at multiples of their
    /// size in the collector's sequence, so each keeps its samples from tick to tick.
    fn points(&self, bounds: Bounds<Pixels>, values: &[f32], slots: usize) -> Vec<Point<Pixels>> {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let slots = slots.max(values.len()).max(2);
        let values = &values[values.len().saturating_sub(slots)..];
        let max = self.max.unwrap_or_else(|| {
            values
                .iter()
                .copied()
                .fold(self.min_max, f32::max)
                // Headroom so the peak doesn't touch the top edge.
                * 1.15
        });
        let range = if max - self.min > 0.0 {
            max - self.min
        } else {
            1.0
        };
        // Half the line width keeps the stroke inside the bounds at 0 and at max.
        let inset = f32::from(self.line_width) / 2.0;
        let y = |v: f32| {
            let t = ((v - self.min) / range).clamp(0.0, 1.0);
            bounds.top() + px(inset + (height - 2.0 * inset) * (1.0 - t))
        };
        let step = width / (slots - 1) as f32;
        let bucket = if step >= 1. {
            1
        } else {
            (3. / step).ceil() as usize
        };
        let first_slot = slots - values.len();
        let at = |i: usize| {
            point(
                bounds.left() + px((first_slot + i) as f32 * step),
                y(values[i]),
            )
        };
        if bucket == 1 || values.len() < 3 {
            return (0..values.len()).map(at).collect();
        }
        let mut out = Vec::with_capacity(values.len() / bucket * 2 + 6);
        out.push(at(0));
        // The sequence number of `values[0]`.
        let base = self.newest.wrapping_sub(values.len() as u64 - 1);
        let mut start = 1;
        while start < values.len() - 1 {
            let into = (base.wrapping_add(start as u64) % bucket as u64) as usize;
            let end = (start + bucket - into).min(values.len() - 1);
            let mut lo = start;
            let mut hi = start;
            for i in start + 1..end {
                if values[i] < values[lo] {
                    lo = i;
                }
                if values[i] > values[hi] {
                    hi = i;
                }
            }
            out.push(at(lo.min(hi)));
            if lo != hi {
                out.push(at(lo.max(hi)));
            }
            start = end;
        }
        out.push(at(values.len() - 1));
        out
    }
}

/// A round top for an axis of rates that shows `values`: 1, 1.5, 2, 3, 5 or 7.5 times a power
/// of ten in the binary unit the axis shows it in (`15 MiB/s`), at least `floor`, with a little
/// headroom so the peak doesn't touch the top edge.
pub fn nice_max(values: impl IntoIterator<Item = f32>, floor: f32) -> f32 {
    let peak = values.into_iter().fold(floor, f32::max) * 1.1;
    if !peak.is_finite() || peak <= 0.0 {
        return floor.max(1.0);
    }
    // The unit format::rate shows it in: up at 1000, by 1024.
    let mut unit = 1.0;
    while peak / unit >= 1000.0 && unit < 1024f32.powi(3) {
        unit *= 1024.0;
    }
    let peak = peak / unit;
    let power = 10f32.powf(peak.log10().floor());
    for step in [1.0, 1.5, 2.0, 3.0, 5.0, 7.5, 10.0] {
        if step * power >= peak {
            return step * power * unit;
        }
    }
    10.0 * power * unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, point, size};

    fn bounds(w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(w), px(h)))
    }

    #[test]
    fn newest_sample_is_on_the_right_edge() {
        let g = Graph::new(gpui::black()).line_width(0.0);
        let pts = g.points(bounds(100., 50.), &[0.0, 50.0, 100.0], 3);
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[0], point(px(0.), px(50.)));
        assert_eq!(pts[1], point(px(50.), px(25.)));
        assert_eq!(pts[2], point(px(100.), px(0.)));
    }

    #[test]
    fn short_history_is_right_aligned() {
        let g = Graph::new(gpui::black()).line_width(0.0);
        let pts = g.points(bounds(100., 50.), &[100.0, 100.0], 5);
        assert_eq!(pts[0].x, px(75.));
        assert_eq!(pts[1].x, px(100.));
    }

    #[test]
    fn nice_maxima() {
        assert_eq!(nice_max([0.0, 3.0], 1.0), 5.0);
        assert_eq!(nice_max([95.0], 1.0), 150.0);
        // In binary units: 20 KiB/s and 1.5 MiB/s.
        assert_eq!(nice_max([], 16_000.0), 20.0 * 1024.0);
        assert_eq!(nice_max([1.2e6], 1.0), 1.5 * 1024.0 * 1024.0);
        assert_eq!(nice_max([f32::NAN], 10.0), 15.0);
    }

    #[test]
    fn dense_samples_keep_peaks_and_endpoints() {
        let g = Graph::new(gpui::black()).line_width(0.0);
        let mut values = vec![10.0; 3600];
        values[514] = 100.;
        values[515] = 0.;
        let pts = g.points(bounds(600., 100.), &values, 3600);
        assert_eq!(pts[0], point(px(0.), px(90.)));
        assert!(
            pts.windows(2)
                .any(|pair| pair[0].y == px(0.) && pair[1].y == px(100.))
        );
        assert!(pts.len() <= 303, "{} points", pts.len());
        assert_eq!(pts.last().map(|p| p.x), Some(px(600.)));
    }

    #[test]
    fn zoomed_out_buckets_hold_still_as_the_line_scrolls() {
        let wave = |i: u64| ((i * 7919) % 101) as f32;
        let at = |newest: u64| {
            let mut g = Graph::new(gpui::black()).line_width(0.0);
            g.newest = newest;
            let values: Vec<f32> = (newest + 1 - 3600..=newest).map(wave).collect();
            g.points(bounds(600., 100.), &values, 3600)
        };
        let (a, b) = (at(10_000), at(10_001));
        let step = 600. / 3599.;
        // Every point inside the line is the same sample one step further left a tick later.
        for p in &a[4..a.len() - 4] {
            assert!(
                b.iter()
                    .any(|q| (f32::from(q.x) - (f32::from(p.x) - step)).abs() < 1e-3 && q.y == p.y),
                "{p:?} moved"
            );
        }
    }
}
