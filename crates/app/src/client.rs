//! What the app knows about the machine, and how it gets it from the collector.
//!
//! The app keeps its own copy of the history it graphs. It fetches the whole hour once, then
//! appends each tick's summary; when it misses a tick (the window was hidden, the collector
//! restarted) it fetches the hour again.

use kounter_proto::{KounterProxy, ProcessInfo, detail, metric, sort, summary};
use std::collections::{HashMap, VecDeque};
use zbus::OwnedVariant;

/// The span of history kept: the most any graph shows.
pub const HISTORY_SECS: u32 = 3600;
/// One hour at the fastest tick (250 ms).
pub const HISTORY_LEN: usize = 14_400;

/// How many samples `seconds` hold at `tick_ms`.
pub fn samples(seconds: u32, tick_ms: u32) -> usize {
    (seconds as usize * 1000)
        .div_ceil(tick_ms.max(1) as usize)
        .max(1)
}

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
    pub threads: Option<u32>,
    pub collector_cpu: f64,
    pub collector_rss: u64,
    pub history_seconds: u32,
    /// `None` when the collector has no GPU it can read.
    pub gpu: Option<Gpu>,
}

/// The GPU's readings from `Summary()`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gpu {
    pub load: f64,
    pub name: String,
    pub source: String,
    pub encoder: Option<f64>,
    pub mem_used: Option<u64>,
    pub mem_total: Option<u64>,
    pub temp: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub clock_mhz: Option<f64>,
    pub fan: Option<f64>,
}

impl Summary {
    fn from_map(m: &HashMap<String, OwnedVariant>) -> Self {
        let f64 = |k| m.get(k).and_then(|v| v.downcast_ref::<f64>().ok());
        let u64 = |k| m.get(k).and_then(|v| v.downcast_ref::<u64>().ok());
        let u32 = |k| m.get(k).and_then(|v| v.downcast_ref::<u32>().ok());
        let string = |k| {
            m.get(k)
                .and_then(|v| v.downcast_ref::<String>().ok())
                .unwrap_or_default()
        };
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
            threads: u32(summary::THREADS),
            collector_cpu: f64(summary::COLLECTOR_CPU).unwrap_or(0.0),
            collector_rss: u64(summary::COLLECTOR_RSS).unwrap_or(0),
            history_seconds: u32(summary::HISTORY_SECONDS).unwrap_or(0),
            gpu: f64(summary::GPU).map(|load| Gpu {
                load,
                name: string(summary::GPU_NAME),
                source: string(summary::GPU_SOURCE),
                encoder: f64(summary::GPU_ENCODER),
                mem_used: u64(summary::GPU_MEM_USED),
                mem_total: u64(summary::GPU_MEM_TOTAL),
                temp: f64(summary::GPU_TEMP),
                power: f64(summary::GPU_POWER),
                power_limit: f64(summary::GPU_POWER_LIMIT),
                clock_mhz: f64(summary::GPU_CLOCK_MHZ),
                fan: f64(summary::GPU_FAN),
            }),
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
    /// GPU load; stays empty without a GPU.
    pub gpu: Series,
    pub threads: Vec<f64>,
    /// The processes the current page asked for, by CPU use.
    pub processes: Vec<ProcessInfo>,
    /// The selected process, as of the last tick.
    pub detail: Option<Detail>,
    /// The process the last detail reply was about (`detail` is `None` if it had exited).
    pub detail_pid: Option<u32>,
}

/// `ProcessDetail()`, decoded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detail {
    pub pid: u32,
    pub ppid: u32,
    pub parent_name: Option<String>,
    pub uid: u32,
    pub user: String,
    pub name: String,
    pub cmdline: String,
    pub app: String,
    pub state: u8,
    pub nice: i32,
    pub threads: u32,
    pub tids: Vec<u32>,
    /// Seconds since the epoch.
    pub start_time: Option<u64>,
    pub cpu: f64,
    pub cpu_history: Vec<f32>,
    pub memory: u64,
    pub pss: Option<u64>,
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// GPU load, percent; `None` when the process doesn't have the GPU open.
    pub gpu: Option<f64>,
    pub gpu_memory: Option<u64>,
}

impl Detail {
    fn from_map(m: &HashMap<String, OwnedVariant>) -> Self {
        let string = |k| {
            m.get(k)
                .and_then(|v| v.downcast_ref::<String>().ok())
                .unwrap_or_default()
        };
        let array = |k| m.get(k).and_then(|v| v.try_clone().ok());
        Self {
            pid: m
                .get(detail::PID)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            ppid: m
                .get(detail::PPID)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            parent_name: m
                .get(detail::PARENT_NAME)
                .and_then(|v| v.downcast_ref::<String>().ok()),
            uid: m
                .get(detail::UID)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            user: string(detail::USER),
            name: string(detail::NAME),
            cmdline: string(detail::CMDLINE),
            app: string(detail::APP),
            state: m
                .get(detail::STATE)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(b'?'),
            nice: m
                .get(detail::NICE)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            threads: m
                .get(detail::THREADS)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            tids: array(detail::TIDS)
                .and_then(|v| Vec::<u32>::try_from(v).ok())
                .unwrap_or_default(),
            start_time: m
                .get(detail::START_TIME)
                .and_then(|v| v.downcast_ref().ok()),
            cpu: m
                .get(detail::CPU)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0.0),
            cpu_history: array(detail::CPU_HISTORY)
                .and_then(|v| Vec::<f64>::try_from(v).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|v| v as f32)
                .collect(),
            memory: m
                .get(detail::MEMORY)
                .and_then(|v| v.downcast_ref().ok())
                .unwrap_or(0),
            pss: m.get(detail::PSS).and_then(|v| v.downcast_ref().ok()),
            read: m.get(detail::READ).and_then(|v| v.downcast_ref().ok()),
            write: m.get(detail::WRITE).and_then(|v| v.downcast_ref().ok()),
            gpu: m.get(detail::GPU).and_then(|v| v.downcast_ref().ok()),
            gpu_memory: m
                .get(detail::GPU_MEMORY)
                .and_then(|v| v.downcast_ref().ok()),
        }
    }

    /// Stopped by a signal (`SIGSTOP`) or a debugger.
    pub fn stopped(&self) -> bool {
        matches!(self.state, b'T' | b't')
    }
}

/// What a view wants fetched on a tick.
#[derive(Debug, Clone, Default)]
pub struct Want {
    /// The `seq` of the last summary applied, to spot a missed tick.
    pub last_seq: Option<u64>,
    /// The tick of the last summary applied: the history held is at that rate.
    pub last_tick: Option<u32>,
    /// Which processes to fetch, by CPU use.
    pub processes: Processes,
    pub filter: String,
    /// The process to fetch details of.
    pub detail: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Processes {
    #[default]
    None,
    /// The busiest few.
    Top(u32),
    All,
}

/// One tick's replies.
#[derive(Debug)]
pub struct Update {
    summary: Summary,
    history: Option<[Vec<f64>; 5]>,
    threads: Vec<f64>,
    processes: Option<Vec<ProcessInfo>>,
    /// The process asked about, and its details unless it is gone.
    detail: Option<(u32, Option<Detail>)>,
}

/// Ask the collector for what `want` needs. Runs off the main thread.
pub async fn fetch(proxy: KounterProxy<'static>, want: Want) -> zbus::Result<Update> {
    let summary = Summary::from_map(&proxy.summary().await?);
    // A gap in `seq` (or a restarted collector counting from zero) means the local history
    // has holes: take the collector's whole hour instead.
    // So does a new tick: the local history is at the old rate.
    let history = if want
        .last_seq
        .is_none_or(|last| summary.seq != last + 1 && summary.seq != last)
        || want.last_tick != Some(summary.tick_ms)
    {
        let secs = HISTORY_SECS;
        Some([
            proxy.history(metric::CPU, secs).await?,
            proxy.history(metric::MEMORY, secs).await?,
            proxy.history(metric::NET_DOWN, secs).await?,
            proxy.history(metric::NET_UP, secs).await?,
            if summary.gpu.is_some() {
                proxy.history(metric::GPU, secs).await?
            } else {
                Vec::new()
            },
        ])
    } else {
        None
    };
    let threads = proxy.per_thread_load().await?;
    let limit = match want.processes {
        Processes::None => None,
        Processes::Top(n) => Some(n),
        Processes::All => Some(0),
    };
    let processes = match limit {
        Some(limit) => Some(proxy.processes(sort::CPU, &want.filter, limit).await?),
        None => None,
    };
    let detail = match want.detail {
        Some(pid) => Some((pid, detail(&proxy, pid).await?)),
        None => None,
    };
    Ok(Update {
        summary,
        history,
        threads,
        processes,
        detail,
    })
}

/// One process's details; `None` if it is gone.
pub async fn detail(proxy: &KounterProxy<'static>, pid: u32) -> zbus::Result<Option<Detail>> {
    match proxy.process_detail(pid).await {
        Ok(m) => Ok(Some(Detail::from_map(&m))),
        // The only error the method returns is "no such process".
        Err(zbus::Error::MethodError(..)) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Data {
    pub fn set_detail(&mut self, pid: u32, detail: Option<Detail>) {
        self.detail = detail;
        self.detail_pid = Some(pid);
    }

    pub fn last_seq(&self) -> Option<u64> {
        self.summary.as_ref().map(|s| s.seq)
    }

    pub fn last_tick(&self) -> Option<u32> {
        self.summary.as_ref().map(|s| s.tick_ms)
    }

    /// How many samples of history `seconds` hold at the collector's tick.
    pub fn samples(&self, seconds: u32) -> usize {
        samples(seconds, self.last_tick().unwrap_or(1000))
    }

    pub fn apply(&mut self, u: Update) {
        let s = &u.summary;
        if let Some([cpu, mem, down, up, gpu]) = &u.history {
            self.cpu.replace(cpu);
            self.mem.replace(mem);
            self.net_down.replace(down);
            self.net_up.replace(up);
            self.gpu.replace(gpu);
        } else if self.last_seq() != Some(s.seq) {
            self.cpu.push(s.cpu);
            self.mem.push(s.mem_percent());
            self.net_down.push(s.net_down.unwrap_or(0.0));
            self.net_up.push(s.net_up.unwrap_or(0.0));
            if let Some(gpu) = &s.gpu {
                self.gpu.push(gpu.load);
            }
        }
        self.threads = u.threads;
        if let Some(processes) = u.processes {
            self.processes = processes;
        }
        if let Some((pid, detail)) = u.detail {
            self.set_detail(pid, detail);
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
            history: history.map(|h| [h.clone(), h.clone(), h.clone(), h.clone(), h]),
            threads: vec![cpu],
            processes: None,
            detail: None,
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
