/// A fixed-size ring of samples, oldest overwritten first. Stored as `f32`: plenty for
/// percentages and rates, and half the memory of `f64`.
#[derive(Debug, Clone)]
pub struct Ring {
    buf: Box<[f32]>,
    /// Index the next sample goes to.
    head: usize,
    len: usize,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0.0; capacity.max(1)].into_boxed_slice(),
            head: 0,
            len: 0,
        }
    }

    /// Change the capacity, keeping the newest samples that fit.
    pub fn resize(&mut self, capacity: usize) {
        let mut r = Ring::new(capacity);
        let keep = self.len.min(r.buf.len());
        for v in self.last(keep) {
            r.push(v);
        }
        *self = r;
    }

    pub fn push(&mut self, value: f64) {
        self.buf[self.head] = value as f32;
        self.head = (self.head + 1) % self.buf.len();
        self.len = (self.len + 1).min(self.buf.len());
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

    /// The last `n` samples averaged down to at most `points` values, oldest first. The
    /// buckets split the samples as evenly as integers allow.
    pub fn downsample(&self, n: usize, points: usize) -> Vec<f64> {
        let n = n.min(self.len);
        if points == 0 || n == 0 {
            return Vec::new();
        }
        if n <= points {
            return self.last(n).collect();
        }
        let samples: Vec<f64> = self.last(n).collect();
        (0..points)
            .map(|i| {
                let from = i * n / points;
                let to = (i + 1) * n / points;
                let bucket = &samples[from..to];
                bucket.iter().sum::<f64>() / bucket.len() as f64
            })
            .collect()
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
    fn resize_keeps_the_newest() {
        let mut r = Ring::new(5);
        for v in 1..=5 {
            r.push(f64::from(v));
        }
        r.resize(3);
        assert_eq!(r.last(10).collect::<Vec<_>>(), [3.0, 4.0, 5.0]);
        r.resize(6);
        r.push(6.0);
        assert_eq!(r.last(10).collect::<Vec<_>>(), [3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn partly_filled() {
        let mut r = Ring::new(10);
        r.push(1.0);
        r.push(2.0);
        assert_eq!(r.last(5).collect::<Vec<_>>(), [1.0, 2.0]);
    }

    #[test]
    fn downsample_averages_buckets() {
        let mut r = Ring::new(100);
        for v in 0..60 {
            r.push(f64::from(v));
        }
        let d = r.downsample(60, 6);
        assert_eq!(d, [4.5, 14.5, 24.5, 34.5, 44.5, 54.5]);
        // Uneven split still covers every sample once.
        assert_eq!(r.downsample(60, 7).len(), 7);
        // Fewer samples than points: returned as they are.
        assert_eq!(r.downsample(3, 10), [57.0, 58.0, 59.0]);
        assert!(r.downsample(60, 0).is_empty());
    }
}
