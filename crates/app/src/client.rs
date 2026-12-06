//! What the app knows about the machine, and how it gets it from the collector.
//!
//! The app keeps its own copy of the history it graphs. It fetches the whole hour once, then
//! appends each tick's summary; when it misses a tick (the window was hidden, the collector
//! restarted) it fetches the hour again.

use kounter_proto::{KounterProxy, ProcessInfo, metric, sort, summary};
use std::collections::{HashMap, VecDeque};
use zbus::OwnedVariant;

/// One hour at the default tick; the most any graph shows.
pub const HISTORY_LEN: usize = 3600;

/// The latest `Summary()`, decoded. Values the collector didn't send are `None`.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub seq: u64,
    pub tick_ms: u32,
    pub cpu: f64,
    pub cpu_threads: u32,
    pub cpu_cores: Option<u32>,
    pub cpu_model: Option<String>,
    pub freq_mhz: Option<f64>,
    pub freq_max_mhz: Option<f64>,
    pub cpu_temp: Option<f64>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub net_down: Option<f64>,
    pub net_up: Option<f64>,
    pub processes: Option<u32>,
    pub collector_cpu: f64,
    pub collector_rss: u64,
    pub history_seconds: u32,
}

impl Summary {
    fn from_map(m: &HashMap<String, OwnedVariant>) -> Self {
        let f64 = |k| m.get(k).and_then(|v| v.downcast_ref::<f64>().ok());
        let u64 = |k| m.get(k).and_then(|v| v.downcast_ref::<u64>().ok());
        let u32 = |k| m.get(k).and_then(|v| v.downcast_ref::<u32>().ok());
        Self {
            seq: u64(summary::SEQ).unwrap_or(0),
            tick_ms: u32(summary::TICK_MS).unwrap_or(1000),
            cpu: f64(summary::CPU).unwrap_or(0.0),
            cpu_threads: u32(summary::CPU_THREADS).unwrap_or(0),
            cpu_cores: u32(summary::CPU_CORES),
            cpu_model: m
                .get(summary::CPU_MODEL)
                .and_then(|v| v.downcast_ref::<String>().ok()),
            freq_mhz: f64(summary::CPU_FREQ_MHZ),
            freq_max_mhz: f64(summary::CPU_FREQ_MAX_MHZ),
            cpu_temp: f64(summary::CPU_TEMP),
            mem_used: u64(summary::MEM_USED).unwrap_or(0),
            mem_total: u64(summary::MEM_TOTAL).unwrap_or(0),
            swap_used: u64(summary::SWAP_USED).unwrap_or(0),
            swap_total: u64(summary::SWAP_TOTAL).unwrap_or(0),
            net_down: f64(summary::NET_DOWN),
            net_up: f64(summary::NET_UP),
            processes: u32(summary::PROCESSES),
            collector_cpu: f64(summary::COLLECTOR_CPU).unwrap_or(0.0),
            collector_rss: u64(summary::COLLECTOR_RSS).unwrap_or(0),
            history_seconds: u32(summary::HISTORY_SECONDS).unwrap_or(0),
        }
    }

    pub fn mem_percent(&self) -> f64 {
        if self.mem_total == 0 {
            0.0
        } else {
            self.mem_used as f64 * 100.0 / self.mem_total as f64
        }
    }
}

/// A metric's recent values, oldest first, at most [`HISTORY_LEN`] of them.
#[derive(Debug, Clone, Default)]
pub struct Series(VecDeque<f32>);

impl Series {
    fn replace(&mut self, values: &[f64]) {
        self.0.clear();
        let skip = values.len().saturating_sub(HISTORY_LEN);
        self.0.extend(values[skip..].iter().map(|&v| v as f32));
    }

    fn push(&mut self, v: f64) {
        if self.0.len() == HISTORY_LEN {
            self.0.pop_front();
        }
        self.0.push_back(v as f32);
    }

    /// The last `n` values, oldest first.
    pub fn last(&self, n: usize) -> Vec<f32> {
        let skip = self.0.len().saturating_sub(n);
        self.0.iter().skip(skip).copied().collect()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<f32> for Series {
    fn from_iter<I: IntoIterator<Item = f32>>(iter: I) -> Self {
        let mut s = Series::default();
        for v in iter {
            s.push(f64::from(v));
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Connecting,
    Running,
    /// No collector answered; the text says why.
    Unavailable(String),
}

/// Everything the views draw from.
#[derive(Debug, Clone, Default)]
pub struct Data {
    pub status: Status,
    /// `None` until the first reply.
    pub summary: Option<Summary>,
    pub cpu: Series,
    pub mem: Series,
    pub net_down: Series,
    pub net_up: Series,
    pub threads: Vec<f64>,
    pub top: Vec<ProcessInfo>,
}

/// What a view wants fetched on a tick.
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// The `seq` of the last summary applied, to spot a missed tick.
    pub last_seq: Option<u64>,
    /// How many processes to fetch, by CPU use; 0 for none.
    pub processes: u32,
    pub filter: String,
}

/// One tick's replies.
#[derive(Debug)]
pub struct Update {
    summary: Summary,
    history: Option<[Vec<f64>; 4]>,
    threads: Vec<f64>,
    top: Option<Vec<ProcessInfo>>,
}

/// Ask the collector for what `want` needs. Runs off the main thread.
pub async fn fetch(proxy: KounterProxy<'static>, want: Want) -> zbus::Result<Update> {
    let summary = Summary::from_map(&proxy.summary().await?);
    // A gap in `seq` (or a restarted collector counting from zero) means the local history
    // has holes: take the collector's whole hour instead.
    let history = if want
        .last_seq
        .is_none_or(|last| summary.seq != last + 1 && summary.seq != last)
    {
        let secs = HISTORY_LEN as u32;
        Some([
            proxy.history(metric::CPU, secs).await?,
            proxy.history(metric::MEMORY, secs).await?,
            proxy.history(metric::NET_DOWN, secs).await?,
            proxy.history(metric::NET_UP, secs).await?,
        ])
    } else {
        None
    };
    let threads = proxy.per_thread_load().await?;
    let top = if want.processes > 0 {
        Some(
            proxy
                .processes(sort::CPU, &want.filter, want.processes)
                .await?,
        )
    } else {
        None
    };
    Ok(Update {
        summary,
        history,
        threads,
        top,
    })
}

impl Data {
    pub fn last_seq(&self) -> Option<u64> {
        self.summary.as_ref().map(|s| s.seq)
    }

    pub fn apply(&mut self, u: Update) {
        let s = &u.summary;
        if let Some([cpu, mem, down, up]) = &u.history {
            self.cpu.replace(cpu);
            self.mem.replace(mem);
            self.net_down.replace(down);
            self.net_up.replace(up);
        } else if self.last_seq() != Some(s.seq) {
            self.cpu.push(s.cpu);
            self.mem.push(s.mem_percent());
            self.net_down.push(s.net_down.unwrap_or(0.0));
            self.net_up.push(s.net_up.unwrap_or(0.0));
        }
        self.threads = u.threads;
        if let Some(top) = u.top {
            self.top = top;
        }
        self.status = Status::Running;
        self.summary = Some(u.summary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(seq: u64, cpu: f64, history: Option<Vec<f64>>) -> Update {
        Update {
            summary: Summary {
                seq,
                cpu,
                ..Summary::default()
            },
            history: history.map(|h| [h.clone(), h.clone(), h.clone(), h]),
            threads: vec![cpu],
            top: None,
        }
    }

    #[test]
    fn appends_ticks_and_replaces_on_history() {
        let mut d = Data::default();
        d.apply(update(5, 9.0, Some(vec![1.0, 2.0, 3.0])));
        assert_eq!(d.cpu.last(10), vec![1.0, 2.0, 3.0]);
        d.apply(update(6, 4.0, None));
        assert_eq!(d.cpu.last(2), vec![3.0, 4.0]);
        // The same tick again (a probe after a quiet spell) adds nothing.
        d.apply(update(6, 4.0, None));
        assert_eq!(d.cpu.len(), 4);
        assert_eq!(d.status, Status::Running);
    }

    #[test]
    fn series_is_capped() {
        let mut s = Series::default();
        for i in 0..HISTORY_LEN + 10 {
            s.push(i as f64);
        }
        assert_eq!(s.len(), HISTORY_LEN);
        assert_eq!(s.last(1), vec![(HISTORY_LEN + 9) as f32]);
        s.replace(&vec![1.0; HISTORY_LEN * 2]);
        assert_eq!(s.len(), HISTORY_LEN);
    }
}
