/// A fixed-size ring of samples, oldest overwritten first. Stored as `f32`: plenty for
/// percentages and rates, and half the memory of `f64`.
#[derive(Debug, Clone)]
pub struct Ring {
    buf: Box<[f32]>,
    /// Index the next sample goes to.
    head: usize,
    len: usize,
    /// Samples pushed since the ring was made, to place buckets by absolute position.
    pushed: u64,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0.0; capacity.max(1)].into_boxed_slice(),
            head: 0,
            len: 0,
            pushed: 0,
        }
    }

    /// Re-time samples taken every `from` as if taken every `to`, keeping as many as fit in
    /// `capacity`: a slower rate keeps the largest sample of each new interval, a faster one
    /// repeats each sample. The newest stays newest, and the span they cover stays the same.
    pub fn resample(
        &mut self,
        from: std::time::Duration,
        to: std::time::Duration,
        capacity: usize,
    ) {
        let (from, to) = (from.as_millis().max(1), to.as_millis().max(1));
        let old: Vec<f64> = self.last(self.len).collect();
        let span = old.len() as u128 * from;
        let n = usize::try_from(span.div_ceil(to))
            .unwrap_or(usize::MAX)
            .min(capacity.max(1));
        let mut r = Ring::new(capacity);
        // New sample j (0 the newest) covers [j·to, (j+1)·to) before now; old sample k covers
        // [k·from, (k+1)·from).
        for j in (0..n as u128).rev() {
            let first = (j * to / from) as usize;
            let last = (((j + 1) * to).div_ceil(from) as usize).clamp(first + 1, old.len());
            let v = (first..last)
                .map(|k| old[old.len() - 1 - k])
                .fold(f64::NEG_INFINITY, f64::max);
            r.push(v);
        }
        r.pushed = self.pushed;
        *self = r;
    }

    pub fn push(&mut self, value: f64) {
        self.buf[self.head] = value as f32;
        self.head = (self.head + 1) % self.buf.len();
        self.len = (self.len + 1).min(self.buf.len());
        self.pushed += 1;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The last `n` samples (or fewer, if there aren't that many), oldest first.
    pub fn last(&self, n: usize) -> impl Iterator<Item = f64> + '_ {
        let n = n.min(self.len);
        let cap = self.buf.len();
        let start = (self.head + cap - n) % cap;
        (0..n).map(move |i| f64::from(self.buf[(start + i) % cap]))
    }

    /// The last `n` samples brought down to at most `points` values, oldest first, each the
    /// largest of its bucket so a one-tick spike still shows. Buckets start at fixed absolute
    /// positions, so each keeps its samples from one tick to the next; the oldest and newest
    /// may be partly filled.
    pub fn downsample(&self, n: usize, points: usize) -> Vec<f64> {
        let n = n.min(self.len);
        if points == 0 || n == 0 {
            return Vec::new();
        }
        if n <= points {
            return self.last(n).collect();
        }
        // n samples at fixed positions touch at most points buckets of this size.
        let size = if points == 1 {
            n
        } else {
            n.div_ceil(points - 1)
        };
        let first = self.pushed - n as u64;
        let mut out: Vec<f64> = Vec::with_capacity(points + 1);
        let mut bucket = u64::MAX;
        for (i, v) in self.last(n).enumerate() {
            let b = (first + i as u64) / size as u64;
            match out.last_mut() {
                Some(top) if b == bucket => *top = top.max(v),
                _ => out.push(v),
            }
            bucket = b;
        }
        let extra = out.len().saturating_sub(points);
        out.drain(..extra);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest() {
        let mut r = Ring::new(3);
        assert!(r.is_empty());
        for v in 1..=5 {
            r.push(f64::from(v));
        }
        assert_eq!(r.len(), 3);
        assert_eq!(r.last(10).collect::<Vec<_>>(), [3.0, 4.0, 5.0]);
        assert_eq!(r.last(2).collect::<Vec<_>>(), [4.0, 5.0]);
        assert_eq!(r.last(0).count(), 0);
    }

    #[test]
    fn resample_keeps_the_span_and_the_peaks() {
        use std::time::Duration;
        let ms = Duration::from_millis;
        let mut r = Ring::new(8);
        for v in [1.0, 2.0, 9.0, 4.0, 5.0, 6.0] {
            r.push(v);
        }
        // 1 s to 2 s: three samples, each the larger of a pair, the newest pair last.
        let mut slow = r.clone();
        slow.resample(ms(1000), ms(2000), 4);
        assert_eq!(slow.last(10).collect::<Vec<_>>(), [2.0, 9.0, 6.0]);
        // 1 s to 500 ms: each sample twice, as many as fit (the newest).
        let mut fast = r.clone();
        fast.resample(ms(1000), ms(500), 8);
        assert_eq!(
            fast.last(10).collect::<Vec<_>>(),
            [9.0, 9.0, 4.0, 4.0, 5.0, 5.0, 6.0, 6.0]
        );
        // Rates that don't divide: 1 s to 750 ms covers 6 s in 8 samples.
        let mut odd = r.clone();
        odd.resample(ms(1000), ms(750), 100);
        assert_eq!(odd.len(), 8);
        assert_eq!(odd.last(1).next(), Some(6.0));
        assert_eq!(odd.last(100).fold(0.0, f64::max), 9.0);
        // Nothing yet: still nothing.
        let mut empty = Ring::new(3);
        empty.resample(ms(1000), ms(250), 12);
        assert!(empty.is_empty());
    }

    #[test]
    fn partly_filled() {
        let mut r = Ring::new(10);
        r.push(1.0);
        r.push(2.0);
        assert_eq!(r.last(5).collect::<Vec<_>>(), [1.0, 2.0]);
    }

    #[test]
    fn downsample_keeps_peaks() {
        let mut r = Ring::new(100);
        for v in 0..60 {
            r.push(f64::from(v));
        }
        // 60 samples into at most 6 values: buckets of 12 at fixed positions.
        assert_eq!(r.downsample(60, 6), [11.0, 23.0, 35.0, 47.0, 59.0]);
        for points in 1..=59 {
            let d = r.downsample(60, points);
            assert!(!d.is_empty() && d.len() <= points, "{points}: {}", d.len());
            assert_eq!(d.last(), Some(&59.0));
        }
        // Fewer samples than points: returned as they are.
        assert_eq!(r.downsample(3, 10), [57.0, 58.0, 59.0]);
        assert!(r.downsample(60, 0).is_empty());

        let mut spike = Ring::new(100);
        for i in 0..60 {
            spike.push(if i == 30 { 100.0 } else { 0.0 });
        }
        assert!(spike.downsample(60, 20).contains(&100.0));
    }

    #[test]
    fn downsample_buckets_hold_still() {
        let mut r = Ring::new(100);
        let wave = |i: u32| f64::from((i * 37) % 11);
        for i in 0..60 {
            r.push(wave(i));
        }
        let before = r.downsample(60, 21);
        // A bucket's worth of ticks later (3), every bucket but the newest is one to the left.
        for i in 60..63 {
            r.push(wave(i));
        }
        let after = r.downsample(60, 21);
        assert_eq!(before[1..], after[..before.len() - 1]);
        // In between, whole buckets keep their value too.
        r.push(wave(63));
        let next = r.downsample(60, 21);
        assert_eq!(after[1..after.len() - 1], next[1..after.len() - 1]);
    }
}
