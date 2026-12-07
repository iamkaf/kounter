//! Line graphs painted as one path each, straight from a slice of samples: no element per
//! point, and nothing kept between frames.

use gpui::{
    App, Bounds, Hsla, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    StrokeOptions, Styled, Window, canvas, fill, point, px, size,
};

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
                window.paint_path(path, self.color.opacity(self.fill));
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

    /// Screen positions of the samples. When there are more samples than about one per two
    /// pixels, neighbours are averaged so the path stays short.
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
        let bucket = ((2.0 / step).ceil() as usize).max(1);
        // The newest sample sits on the right edge; earlier ones step left from there.
        let first_slot = slots - values.len();
        let mut out = Vec::with_capacity(values.len() / bucket + 1);
        let mut i = 0;
        while i < values.len() {
            let end = (i + bucket).min(values.len());
            let chunk = &values[i..end];
            let avg = chunk.iter().sum::<f32>() / chunk.len() as f32;
            let slot = (first_slot + end - 1) as f32;
            out.push(point(bounds.left() + px(slot * step), y(avg)));
            i = end;
        }
        out
    }
}

/// A round top for an axis that shows `values`: 1, 1.5, 2, 3, 5 or 7.5 times a power of ten, at least
/// `floor`, with a little headroom so the peak doesn't touch the top edge.
pub fn nice_max(values: impl IntoIterator<Item = f32>, floor: f32) -> f32 {
    let peak = values.into_iter().fold(floor, f32::max) * 1.1;
    if !peak.is_finite() || peak <= 0.0 {
        return floor.max(1.0);
    }
    let power = 10f32.powf(peak.log10().floor());
    for step in [1.0, 1.5, 2.0, 3.0, 5.0, 7.5, 10.0] {
        if step * power >= peak {
            return step * power;
        }
    }
    10.0 * power
}

/// A ring gauge: a full circle in `track`, and an arc in `color` clockwise from the top for
/// `frac` (0 to 1) of the way round. Fills its parent; the ring fits the smaller side.
pub fn ring(frac: f32, width: f32, color: Hsla, track: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _: &mut App| {
            let stroke = |w: f32| {
                PathBuilder::stroke(px(w)).with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: w,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..StrokeOptions::default()
                }))
            };
            let side = f32::from(bounds.size.width.min(bounds.size.height));
            let radius = (side - width) / 2.0;
            let center = bounds.center();
            let at = |turn: f32| {
                let a = turn * std::f32::consts::TAU;
                point(
                    center.x + px(radius * a.sin()),
                    center.y - px(radius * a.cos()),
                )
            };
            let arc = |to: f32| {
                let mut path = stroke(width);
                // About one segment per 3 px of arc keeps the curve smooth.
                let steps = ((to * radius * std::f32::consts::TAU / 3.0).ceil() as usize).max(2);
                path.move_to(at(0.0));
                for i in 1..=steps {
                    path.line_to(at(to * i as f32 / steps as f32));
                }
                path.build()
            };
            if let Ok(path) = arc(1.0) {
                window.paint_path(path, track);
            }
            let frac = frac.clamp(0.0, 1.0);
            if frac > 0.0
                && let Ok(path) = arc(frac)
            {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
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
        assert_eq!(nice_max([], 16_000.0), 20_000.0);
        assert_eq!(nice_max([1.2e6], 1.0), 1.5e6);
        assert_eq!(nice_max([f32::NAN], 10.0), 15.0);
    }

    #[test]
    fn dense_samples_are_averaged() {
        let g = Graph::new(gpui::black()).line_width(0.0);
        let values = vec![10.0; 3600];
        let pts = g.points(bounds(600., 100.), &values, 3600);
        assert!(pts.len() <= 301, "{} points", pts.len());
        assert_eq!(pts.last().map(|p| p.x), Some(px(600.)));
    }
}
