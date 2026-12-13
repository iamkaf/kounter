//! The tray icons, drawn into ARGB32 pixmaps: CPU as bars (the last few seconds), memory as a
//! box filling up, GPU as a ring. Plain pixel loops: the icons are 24 or 48 pixels square.

/// Kounter's series colors, as in the app's theme.
pub const CPU: u32 = 0x5CC8FF;
pub const MEMORY: u32 = 0xC9CDD3;
pub const GPU: u32 = 0xFFA94D;

/// The part of an icon's color the empty parts (tracks) get.
const TRACK: f32 = 0.28;

/// A square ARGB32 image, rows top to bottom, each pixel A, R, G, B (network byte order, as
/// StatusNotifierItem wants).
pub struct Pixmap {
    pub size: usize,
    pub data: Vec<u8>,
}

impl Pixmap {
    fn new(size: usize) -> Self {
        Self {
            size,
            data: vec![0; size * size * 4],
        }
    }

    /// Blend `color` at `coverage` (0 to 1) over the pixel.
    fn put(&mut self, x: usize, y: usize, color: u32, coverage: f32) {
        if x >= self.size || y >= self.size || coverage <= 0.0 {
            return;
        }
        let i = (y * self.size + x) * 4;
        let src_a = coverage.min(1.0);
        let dst_a = f32::from(self.data[i]) / 255.0;
        let out_a = src_a + dst_a * (1.0 - src_a);
        let channel = |shift: u32, dst: u8| {
            let s = ((color >> shift) & 0xFF) as f32;
            let d = f32::from(dst);
            ((s * src_a + d * dst_a * (1.0 - src_a)) / out_a.max(f32::EPSILON)).round() as u8
        };
        self.data[i + 1] = channel(16, self.data[i + 1]);
        self.data[i + 2] = channel(8, self.data[i + 2]);
        self.data[i + 3] = channel(0, self.data[i + 3]);
        self.data[i] = (out_a * 255.0).round() as u8;
    }

    /// Fill a rectangle given in fractional pixels, with partial coverage at its edges.
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32, alpha: f32) {
        let (xa, xb) = (x0.floor().max(0.0) as usize, x1.ceil().max(0.0) as usize);
        let (ya, yb) = (y0.floor().max(0.0) as usize, y1.ceil().max(0.0) as usize);
        for y in ya..yb {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            for x in xa..xb {
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                self.put(x, y, color, cx * cy * alpha);
            }
        }
    }

    /// Put a thin dark edge under everything drawn, so the light shapes still stand out on a
    /// light panel. On a dark one it barely shows.
    fn edge(&mut self) {
        const STRENGTH: f32 = 0.55;
        let n = self.size;
        let alpha: Vec<f32> = self
            .data
            .chunks(4)
            .map(|px| f32::from(px[0]) / 255.0)
            .collect();
        for y in 0..n {
            for x in 0..n {
                let mut near = 0.0f32;
                for (dx, dy) in [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ] {
                    let (nx, ny) = (x as isize + dx, y as isize + dy);
                    if (0..n as isize).contains(&nx) && (0..n as isize).contains(&ny) {
                        near = near.max(alpha[ny as usize * n + nx as usize]);
                    }
                }
                let under = near * STRENGTH;
                let i = (y * n + x) * 4;
                let a = alpha[y * n + x];
                if under <= a {
                    continue;
                }
                // The pixel over a black edge of alpha `under`.
                let out = a + under * (1.0 - a);
                for c in 1..4 {
                    self.data[i + c] = (f32::from(self.data[i + c]) * a / out).round() as u8;
                }
                self.data[i] = (out * 255.0).round() as u8;
            }
        }
    }

    /// The alpha of the pixel at (x, y).
    #[cfg(test)]
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.data[(y * self.size + x) * 4]
    }
}

/// CPU: one bar per value (percent, oldest first), tallest at 100%.
pub fn bars(size: usize, values: &[f64]) -> Pixmap {
    let mut p = Pixmap::new(size);
    let s = size as f32 / 24.0;
    let n = values.len().max(1);
    let gap = 2.0 * s;
    let (left, right, top, bottom) = (
        2.0 * s,
        size as f32 - 2.0 * s,
        3.0 * s,
        size as f32 - 3.0 * s,
    );
    let width = (right - left - gap * (n - 1) as f32) / n as f32;
    for (i, &v) in values.iter().enumerate() {
        let x0 = left + i as f32 * (width + gap);
        p.rect(x0, top, x0 + width, bottom, CPU, TRACK);
        let frac = (v / 100.0).clamp(0.0, 1.0) as f32;
        // Even an idle CPU shows a sliver, so the icon never looks empty.
        let h = ((bottom - top) * frac).max(s);
        p.rect(x0, bottom - h, x0 + width, bottom, CPU, 1.0);
    }
    p.edge();
    p
}

/// Memory: a box filled from the bottom by `frac` (0 to 1).
pub fn fill(size: usize, frac: f64) -> Pixmap {
    let mut p = Pixmap::new(size);
    let s = size as f32 / 24.0;
    let (x0, x1, y0, y1) = (
        4.0 * s,
        size as f32 - 4.0 * s,
        3.0 * s,
        size as f32 - 3.0 * s,
    );
    let line = 1.5 * s;
    // The outline.
    p.rect(x0, y0, x1, y0 + line, MEMORY, 1.0);
    p.rect(x0, y1 - line, x1, y1, MEMORY, 1.0);
    p.rect(x0, y0 + line, x0 + line, y1 - line, MEMORY, 1.0);
    p.rect(x1 - line, y0 + line, x1, y1 - line, MEMORY, 1.0);
    // Inside: the track, then the used part.
    let (ix0, ix1, iy0, iy1) = (x0 + line + s, x1 - line - s, y0 + line + s, y1 - line - s);
    p.rect(ix0, iy0, ix1, iy1, MEMORY, TRACK * 0.6);
    let h = (iy1 - iy0) * frac.clamp(0.0, 1.0) as f32;
    p.rect(ix0, iy1 - h, ix1, iy1, MEMORY, 1.0);
    p.edge();
    p
}

/// GPU: a ring, filled clockwise from the top by `frac` (0 to 1).
pub fn ring(size: usize, frac: f64) -> Pixmap {
    let mut p = Pixmap::new(size);
    let c = size as f32 / 2.0;
    let outer = c - size as f32 / 24.0 * 2.0;
    let inner = outer - size as f32 / 24.0 * 4.0;
    let frac = frac.clamp(0.0, 1.0) as f32;
    // Four samples per pixel along each axis smooth the edges and the arc's ends.
    const N: usize = 4;
    for y in 0..size {
        for x in 0..size {
            let (mut track, mut arc) = (0.0, 0.0);
            for sy in 0..N {
                for sx in 0..N {
                    let dx = x as f32 + (sx as f32 + 0.5) / N as f32 - c;
                    let dy = y as f32 + (sy as f32 + 0.5) / N as f32 - c;
                    let r = (dx * dx + dy * dy).sqrt();
                    if r < inner || r > outer {
                        continue;
                    }
                    // Clockwise from the top, 0 to 1.
                    let turn = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
                    if turn < frac {
                        arc += 1.0;
                    } else {
                        track += 1.0;
                    }
                }
            }
            let total = (N * N) as f32;
            p.put(x, y, GPU, track / total * TRACK);
            p.put(x, y, GPU, arc / total);
        }
    }
    p.edge();
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_format() {
        for size in [24, 48] {
            for p in [bars(size, &[10.0, 90.0]), fill(size, 0.5), ring(size, 0.4)] {
                assert_eq!(p.size, size);
                assert_eq!(p.data.len(), size * size * 4);
            }
        }
    }

    #[test]
    fn bars_rise_with_load() {
        let p = bars(24, &[0.0, 100.0]);
        // Near the top, the full bar is opaque and the idle one shows only its track.
        let y = 4;
        let full = (12..22).map(|x| p.alpha(x, y)).max().unwrap_or(0);
        let idle = (2..11).map(|x| p.alpha(x, y)).max().unwrap_or(0);
        assert_eq!(full, 255);
        assert!(idle < 100, "{idle}");
    }

    #[test]
    fn memory_fills_from_the_bottom() {
        let p = fill(24, 0.5);
        // The inside runs from y 5.5 to 18.5: filled below 12, track above.
        assert_eq!(p.alpha(12, 15), 255);
        assert!(p.alpha(12, 8) < 100, "{}", p.alpha(12, 8));
    }

    #[test]
    fn shapes_have_a_dark_edge_for_light_panels() {
        let p = ring(24, 1.0);
        // At the ring's outer edge (radius 10 around 12, 12): the color darkened by the edge
        // under it, and more opaque than the ring's own coverage there.
        let i = (12 * 24 + 22) * 4;
        assert!(p.data[i] > 120, "alpha {}", p.data[i]);
        assert!(p.data[i + 1] < 0xE0, "{:?}", &p.data[i..i + 4]);
        // Inside, the color is the GPU's.
        let i = (12 * 24 + 20) * 4;
        assert_eq!(p.data[i], 255);
        assert_eq!(p.data[i + 1], 0xFF);
    }

    #[test]
    fn ring_goes_clockwise_from_the_top() {
        let p = ring(24, 0.25);
        // Right of the top: in the arc. Left of the top: only the track.
        // The ring spans radius 6 to 10 around (12, 12).
        assert!(p.alpha(15, 4) > 200, "{}", p.alpha(15, 4));
        assert!(p.alpha(8, 4) < 120, "{}", p.alpha(8, 4));
        // The middle stays clear.
        assert_eq!(p.alpha(12, 12), 0);
    }
}

#[cfg(test)]
mod dump {
    /// `KOUNTER_ICON_DUMP=dir cargo test -p kounter-tray dump`: write the icons as raw ARGB
    /// files to look at.
    #[test]
    fn dump() {
        let Some(dir) = std::env::var_os("KOUNTER_ICON_DUMP") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        for (name, p) in [
            ("cpu", super::bars(48, &[12.0, 35.0, 80.0, 55.0, 20.0])),
            ("memory", super::fill(48, 0.41)),
            ("gpu", super::ring(48, 0.38)),
            ("cpu24", super::bars(24, &[12.0, 35.0, 80.0, 55.0, 20.0])),
            ("memory24", super::fill(24, 0.41)),
            ("gpu24", super::ring(24, 0.38)),
        ] {
            std::fs::write(dir.join(format!("{name}.argb")), &p.data).unwrap();
        }
    }
}
