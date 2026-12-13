//! What the app knows about the machine, and how it gets it from the collector.
//!
//! The app keeps its own copy of the history it graphs. It fetches the whole hour once, then
//! appends each tick's summary; when it misses a tick (the window was hidden, the collector
//! restarted) it fetches the hour again.

use kounter_proto::{
    DiskInfo, FilesystemInfo, InterfaceInfo, KounterProxy, ProcessInfo, SensorInfo, detail, metric,
    summary,
};
use std::collections::{HashMap, VecDeque};
use zbus::{OwnedVariant, fdo};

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

/// A unique name identifies its owner for the lifetime of one bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectorId {
    bus: zbus::OwnedGuid,
    owner: Option<zbus::names::OwnedUniqueName>,
}

/// The latest `Summary()`, decoded. Values the collector didn't send are `None`.
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub collector: Option<CollectorId>,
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
    /// Memory nothing uses; between this and `mem_used` lies cache.
    pub mem_free: Option<u64>,
    pub swap_used: u64,
    pub swap_total: u64,
    pub net_down: Option<f64>,
    pub net_up: Option<f64>,
    /// The fastest download and upload seen on this machine.
    pub net_peak: Option<(f64, f64)>,
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    /// The 1, 5 and 15 minute load averages.
    pub load: Option<[f64; 3]>,
    /// Seconds since boot.
    pub uptime: Option<u64>,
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
    async fn read(proxy: &KounterProxy<'_>) -> zbus::Result<Self> {
        // Use the sender of this very reply. Looking up the bus name separately
        // could identify a different owner if the collector restarts in between.
        let reply = proxy.inner().call_method("Summary", &()).await?;
        let collector = CollectorId {
            bus: proxy.inner().connection().server_guid().clone(),
            owner: reply.header().sender().map(|name| name.to_owned().into()),
        };
        Ok(Self::from_map(&reply.body().deserialize()?, collector))
    }

    fn from_map(m: &HashMap<String, OwnedVariant>, collector: CollectorId) -> Self {
        let f64 = |k| m.get(k).and_then(|v| v.downcast_ref::<f64>().ok());
        let u64 = |k| m.get(k).and_then(|v| v.downcast_ref::<u64>().ok());
        let u32 = |k| m.get(k).and_then(|v| v.downcast_ref::<u32>().ok());
        let string = |k| {
            m.get(k)
                .and_then(|v| v.downcast_ref::<String>().ok())
                .unwrap_or_default()
        };
        Self {
            collector: Some(collector),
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
            mem_free: u64(summary::MEM_FREE),
            swap_used: u64(summary::SWAP_USED).unwrap_or(0),
            swap_total: u64(summary::SWAP_TOTAL).unwrap_or(0),
            net_down: f64(summary::NET_DOWN),
            net_up: f64(summary::NET_UP),
            net_peak: f64(summary::NET_PEAK_DOWN).zip(f64(summary::NET_PEAK_UP)),
            disk_read: f64(summary::DISK_READ),
            disk_write: f64(summary::DISK_WRITE),
            load: match (
                f64(summary::LOAD_1),
                f64(summary::LOAD_5),
                f64(summary::LOAD_15),
            ) {
                (Some(a), Some(b), Some(c)) => Some([a, b, c]),
                _ => None,
            },
            uptime: u64(summary::UPTIME),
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

    /// Cache the kernel gives back when asked: neither used nor free.
    pub fn mem_cache(&self) -> Option<u64> {
        let free = self.mem_free?;
        Some(
            self.mem_total
                .saturating_sub(self.mem_used)
                .saturating_sub(free),
        )
    }

    pub fn swap_percent(&self) -> f64 {
        if self.swap_total == 0 {
            0.0
        } else {
            self.swap_used as f64 * 100.0 / self.swap_total as f64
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
        self.push_capped(v, HISTORY_LEN);
    }

    fn push_capped(&mut self, v: f64, cap: usize) {
        while self.0.len() >= cap {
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

    /// Offset zero is the most recent sample.
    pub(crate) fn sample_at_offset(&self, offset: usize) -> Option<f32> {
        self.0.iter().rev().nth(offset).copied()
    }

    /// The newest value.
    pub fn latest(&self) -> Option<f32> {
        self.0.back().copied()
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
    pub swap: Series,
    pub net_down: Series,
    pub net_up: Series,
    pub disk_read: Series,
    pub disk_write: Series,
    /// GPU load and video memory, percent; stay empty without a GPU.
    pub gpu: Series,
    pub gpu_mem: Series,
    pub threads: Vec<f64>,
    /// Each hardware thread's load. Filled from the collector's history when the CPU page
    /// asks (see [`Want::thread_history`]), then from each tick.
    pub thread_history: Vec<Series>,
    /// `thread_history` holds the collector's history, not just the ticks since some point.
    pub thread_history_full: bool,
    /// The processes the current page asked for.
    pub processes: Vec<ProcessInfo>,
    /// The filter `processes` was fetched with.
    pub processes_filter: String,
    /// What the Disks, Network and Sensors pages show, as of the last tick they were open.
    pub disks: Vec<DiskInfo>,
    /// None until the first mount usage reply for this visit to Disks.
    pub filesystems: Option<Vec<FilesystemInfo>>,
    pub interfaces: Vec<InterfaceInfo>,
    pub sensors: Vec<SensorInfo>,
    /// Recent readings of each disk (read, write), interface (down, up) and sensor, kept
    /// while their page is open.
    pub recent: Recent,
    /// The selected process, as of the last tick.
    pub detail: Option<Detail>,
    /// The process the last detail reply was about (`detail` is `None` if it had exited).
    pub detail_pid: Option<u32>,
}

/// Short histories of things the collector doesn't keep histories of, by name. Only
/// readings from consecutive ticks are kept together: one that missed a tick (the page
/// wasn't shown, or a fetch failed) starts over.
#[derive(Debug, Clone, Default)]
pub struct Recent {
    seq: Option<u64>,
    pairs: HashMap<String, (u64, Series, Series)>,
    singles: HashMap<String, (u64, Series)>,
}

/// How many readings [`Recent`] keeps of each.
pub const RECENT_LEN: usize = 240;

impl Recent {
    /// Start a tick's readings. False if this tick's were already taken.
    pub fn begin(&mut self, seq: u64) -> bool {
        if self.seq == Some(seq) {
            return false;
        }
        self.seq = Some(seq);
        true
    }

    /// Whether a series last pushed at `last` can take this tick's reading.
    fn follows(&self, last: u64) -> bool {
        self.seq.is_some_and(|seq| last.checked_add(1) == Some(seq))
    }

    pub fn push_pair(&mut self, key: &str, a: f64, b: f64) {
        let seq = self.seq.unwrap_or(0);
        let follows = self.pairs.get(key).is_some_and(|e| self.follows(e.0));
        let e = self.pairs.entry(key.to_owned()).or_default();
        if !follows {
            *e = Default::default();
        }
        e.0 = seq;
        e.1.push_capped(a, RECENT_LEN);
        e.2.push_capped(b, RECENT_LEN);
    }

    pub fn push(&mut self, key: &str, v: f64) {
        let seq = self.seq.unwrap_or(0);
        let follows = self.singles.get(key).is_some_and(|e| self.follows(e.0));
        let e = self.singles.entry(key.to_owned()).or_default();
        if !follows {
            *e = Default::default();
        }
        e.0 = seq;
        e.1.push_capped(v, RECENT_LEN);
    }

    pub fn pair(&self, key: &str) -> Option<(&Series, &Series)> {
        self.pairs.get(key).map(|(_, a, b)| (a, b))
    }

    pub fn single(&self, key: &str) -> Option<&Series> {
        self.singles.get(key).map(|(_, s)| s)
    }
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
    /// Only samples from the same collector can extend the local history.
    pub last_collector: Option<CollectorId>,
    /// The `seq` of the last summary applied, to spot a missed tick.
    pub last_seq: Option<u64>,
    /// The tick of the last summary applied: the history held is at that rate.
    pub last_tick: Option<u32>,
    /// Which processes to fetch.
    pub processes: Processes,
    pub filter: String,
    /// The process to fetch details of.
    pub detail: Option<u32>,
    /// The CPU page is showing each hardware thread's history.
    pub thread_history: bool,
    /// Already loaded for the last sequence, so only refill it after a gap.
    pub thread_history_full: bool,
    pub disks: bool,
    pub filesystems: bool,
    pub interfaces: bool,
    pub sensors: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Processes {
    #[default]
    None,
    /// The busiest few, by a [`kounter_proto::sort`] key.
    Top(u32, &'static str),
    /// All of them, by CPU use.
    All,
}

/// One tick's replies.
#[derive(Debug, Default)]
pub struct Update {
    summary: Summary,
    history: Option<History>,
    threads: Vec<f64>,
    thread_history: Option<Vec<Vec<f64>>>,
    /// The processes asked for, and the filter they were asked with.
    processes: Option<(Vec<ProcessInfo>, String)>,
    /// The process asked about, and its details unless it is gone.
    detail: Option<(u32, Option<Detail>)>,
    disks: Option<Vec<DiskInfo>>,
    filesystems: Option<Vec<FilesystemInfo>>,
    interfaces: Option<Vec<InterfaceInfo>>,
    sensors: Option<Vec<SensorInfo>>,
}

impl Update {
    pub(crate) fn has_processes(&self) -> bool {
        self.processes.is_some()
    }

    pub(crate) fn discard_processes(&mut self) {
        self.processes = None;
        self.detail = None;
    }
}

/// The collector's hour of each graphed metric.
#[derive(Debug, Default)]
struct History {
    cpu: Vec<f64>,
    mem: Vec<f64>,
    swap: Vec<f64>,
    net_down: Vec<f64>,
    net_up: Vec<f64>,
    disk_read: Vec<f64>,
    disk_write: Vec<f64>,
    gpu: Vec<f64>,
    gpu_mem: Vec<f64>,
}

/// A reply from a method, or about a metric, an older collector may not have: empty if it
/// doesn't. It answers `UnknownMethod` for the one and `InvalidArgs` for the other.
fn optional<T: Default>(reply: zbus::Result<T>) -> zbus::Result<T> {
    match reply {
        Err(zbus::Error::FDO(e))
            if matches!(
                *e,
                fdo::Error::UnknownMethod(_) | fdo::Error::InvalidArgs(_)
            ) =>
        {
            Ok(T::default())
        }
        other => other,
    }
}

/// A list the collector reads from hardware when asked. When that read is stuck (a mount
/// that doesn't answer), the collector gives up after a few seconds: keep the last list
/// rather than fail the whole update.
fn from_hardware<T: Default>(reply: zbus::Result<T>) -> zbus::Result<Option<T>> {
    match reply {
        Err(zbus::Error::FDO(e)) if matches!(*e, fdo::Error::Failed(_)) => Ok(None),
        other => optional(other).map(Some),
    }
}

/// Ask the collector for what `want` needs. Runs off the main thread.
pub async fn fetch(proxy: KounterProxy<'static>, want: Want) -> zbus::Result<Update> {
    let mut summary = Summary::read(&proxy).await?;
    // Each history is a separate call. If a tick lands between them, retry
    // from its summary before fetching the page's lists. Bound retries so a
    // consistently slow collector goes through the feed's usual backoff.
    for _ in 0..3 {
        let mut update = fetch_samples(&proxy, &want, summary).await?;
        if update.history.is_some() || update.thread_history.is_some() {
            let after = Summary::read(&proxy).await?;
            if after.collector != update.summary.collector
                || after.seq != update.summary.seq
                || after.tick_ms != update.summary.tick_ms
            {
                summary = after;
                continue;
            }
        }
        page_extras(&proxy, &want, &mut update).await?;
        return Ok(update);
    }
    Err(zbus::Error::Failure(
        "history changed during every read".into(),
    ))
}

async fn fetch_samples(
    proxy: &KounterProxy<'static>,
    want: &Want,
    summary: Summary,
) -> zbus::Result<Update> {
    // A new collector can reach the same sequence and tick rate while hidden.
    let refetch = want.last_collector != summary.collector
        || want
            .last_seq
            .is_none_or(|last| summary.seq != last + 1 && summary.seq != last)
        || want.last_tick != Some(summary.tick_ms);
    let history = if refetch {
        let secs = HISTORY_SECS;
        let gpu = summary.gpu.is_some();
        let of = |m| proxy.history(m, secs);
        Some(History {
            cpu: of(metric::CPU).await?,
            mem: of(metric::MEMORY).await?,
            swap: of(metric::SWAP).await?,
            net_down: of(metric::NET_DOWN).await?,
            net_up: of(metric::NET_UP).await?,
            disk_read: optional(of(metric::DISK_READ).await)?,
            disk_write: optional(of(metric::DISK_WRITE).await)?,
            gpu: if gpu {
                of(metric::GPU).await?
            } else {
                Vec::new()
            },
            gpu_mem: if gpu {
                of(metric::GPU_MEMORY).await?
            } else {
                Vec::new()
            },
        })
    } else {
        None
    };
    let threads = proxy.per_thread_load().await?;
    let thread_history = if want.thread_history && (refetch || !want.thread_history_full) {
        Some(fetch_thread_history(proxy, threads.len()).await?)
    } else {
        None
    };
    Ok(Update {
        summary,
        history,
        threads,
        thread_history,
        ..Update::default()
    })
}

async fn fetch_thread_history(
    proxy: &KounterProxy<'static>,
    threads: usize,
) -> zbus::Result<Vec<Vec<f64>>> {
    let mut all = Vec::with_capacity(threads);
    for i in 0..threads {
        let name = format!("{}{i}", metric::CPU_THREAD_PREFIX);
        all.push(proxy.history(&name, THREAD_HISTORY_SECS).await?);
    }
    Ok(all)
}

/// What a page shows besides the summary and the graphs' history: for showing a page as soon
/// as it is opened, between ticks. Apply with [`Data::apply_page`].
pub async fn fetch_page(proxy: KounterProxy<'static>, want: Want) -> zbus::Result<Update> {
    let mut update = Update::default();
    if want.thread_history && !want.thread_history_full {
        let threads = proxy.per_thread_load().await?.len();
        update.thread_history = Some(fetch_thread_history(&proxy, threads).await?);
    }
    page_extras(&proxy, &want, &mut update).await?;
    Ok(update)
}

async fn page_extras(
    proxy: &KounterProxy<'static>,
    want: &Want,
    u: &mut Update,
) -> zbus::Result<()> {
    let list = match want.processes {
        Processes::None => None,
        Processes::Top(n, by) => Some(proxy.processes(by, &want.filter, n).await?),
        Processes::All => Some(
            proxy
                .processes(kounter_proto::sort::CPU, &want.filter, 0)
                .await?,
        ),
    };
    u.processes = list.map(|list| (list, want.filter.clone()));
    if let Some(pid) = want.detail {
        u.detail = Some((pid, detail(proxy, pid).await?));
    }
    if want.disks {
        u.disks = Some(optional(proxy.disks().await)?);
    }
    if want.filesystems {
        u.filesystems = from_hardware(proxy.filesystems().await)?;
    }
    if want.interfaces {
        u.interfaces = Some(optional(proxy.interfaces().await)?);
    }
    if want.sensors {
        u.sensors = from_hardware(proxy.sensors().await)?;
    }
    Ok(())
}

/// How much of each hardware thread's history the CPU page shows.
pub const THREAD_HISTORY_SECS: u32 = 60;

/// One process's details; `None` if it is gone.
pub async fn detail(proxy: &KounterProxy<'static>, pid: u32) -> zbus::Result<Option<Detail>> {
    detail_reply(proxy.process_detail(pid).await)
}

fn detail_reply(
    reply: zbus::Result<HashMap<String, OwnedVariant>>,
) -> zbus::Result<Option<Detail>> {
    match reply {
        Ok(m) => Ok(Some(Detail::from_map(&m))),
        // The collector's answer for a process that is gone.
        Err(zbus::Error::FDO(e)) if matches!(*e, fdo::Error::InvalidArgs(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Data {
    pub fn set_detail(&mut self, pid: u32, detail: Option<Detail>) {
        self.detail = detail;
        self.detail_pid = Some(pid);
    }

    pub fn last_collector(&self) -> Option<CollectorId> {
        self.summary.as_ref()?.collector.clone()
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

    /// Take what [`fetch_page`] fetched: the page's lists, not the graphs.
    pub fn apply_page(&mut self, u: Update) {
        let tick = self.last_tick().unwrap_or(1000);
        if let Some(all) = &u.thread_history {
            self.set_thread_history(all, tick);
        }
        if let Some((processes, filter)) = u.processes {
            self.processes = processes;
            self.processes_filter = filter;
        }
        if let Some((pid, detail)) = u.detail {
            self.set_detail(pid, detail);
        }
        if let Some(disks) = u.disks {
            self.disks = disks;
        }
        if let Some(filesystems) = u.filesystems {
            self.filesystems = Some(filesystems);
        }
        if let Some(interfaces) = u.interfaces {
            self.interfaces = interfaces;
        }
        if let Some(sensors) = u.sensors {
            self.sensors = sensors;
        }
    }

    fn set_thread_history(&mut self, all: &[Vec<f64>], tick_ms: u32) {
        let len = samples(THREAD_HISTORY_SECS, tick_ms);
        self.thread_history = all
            .iter()
            .map(|h| {
                let mut series = Series::default();
                series.replace(&h[h.len().saturating_sub(len)..]);
                series
            })
            .collect();
        self.thread_history_full = true;
    }

    /// Apply a tick, returning whether it superseded a different collector.
    pub fn apply(&mut self, u: Update) -> bool {
        let s = &u.summary;
        let restarted = self
            .summary
            .as_ref()
            .is_some_and(|old| old.collector != s.collector);
        if restarted {
            *self = Self::default();
        }
        let new_tick = self.last_seq() != Some(s.seq);
        if let Some(h) = &u.history {
            self.cpu.replace(&h.cpu);
            self.mem.replace(&h.mem);
            self.swap.replace(&h.swap);
            self.net_down.replace(&h.net_down);
            self.net_up.replace(&h.net_up);
            self.disk_read.replace(&h.disk_read);
            self.disk_write.replace(&h.disk_write);
            self.gpu.replace(&h.gpu);
            self.gpu_mem.replace(&h.gpu_mem);
            // Never append this tick to threads from before the gap. The CPU
            // page supplies fresh histories below, other pages start over.
            self.thread_history.clear();
            self.thread_history_full = false;
        } else if new_tick {
            self.cpu.push(s.cpu);
            self.mem.push(s.mem_percent());
            self.swap.push(s.swap_percent());
            self.net_down.push(s.net_down.unwrap_or(0.0));
            self.net_up.push(s.net_up.unwrap_or(0.0));
            self.disk_read.push(s.disk_read.unwrap_or(0.0));
            self.disk_write.push(s.disk_write.unwrap_or(0.0));
            if let Some(gpu) = &s.gpu {
                self.gpu.push(gpu.load);
                self.gpu_mem.push(match (gpu.mem_used, gpu.mem_total) {
                    (Some(used), Some(total)) if total > 0 => used as f64 * 100.0 / total as f64,
                    _ => 0.0,
                });
            }
        }
        let thread_len = samples(THREAD_HISTORY_SECS, s.tick_ms);
        if let Some(all) = &u.thread_history {
            self.set_thread_history(all, s.tick_ms);
        } else if new_tick {
            self.thread_history
                .resize_with(u.threads.len(), Series::default);
            for (series, &load) in self.thread_history.iter_mut().zip(&u.threads) {
                series.push_capped(load, thread_len);
            }
        }
        self.threads = u.threads;
        if let Some((processes, filter)) = u.processes {
            self.processes = processes;
            self.processes_filter = filter;
        }
        if let Some((pid, detail)) = u.detail {
            self.set_detail(pid, detail);
        }
        let fresh = self.recent.begin(s.seq);
        if let Some(disks) = u.disks {
            if fresh {
                for d in &disks {
                    self.recent.push_pair(&d.name, d.read, d.write);
                }
            }
            self.disks = disks;
        }
        if let Some(filesystems) = u.filesystems {
            self.filesystems = Some(filesystems);
        }
        if let Some(interfaces) = u.interfaces {
            if fresh {
                for i in &interfaces {
                    self.recent.push_pair(&i.name, i.down, i.up);
                }
            }
            self.interfaces = interfaces;
        }
        if let Some(sensors) = u.sensors {
            if fresh {
                for sensor in &sensors {
                    self.recent.push(&sensor.id, sensor.value);
                }
            }
            self.sensors = sensors;
        }
        self.status = Status::Running;
        self.summary = Some(u.summary);
        restarted
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Serve the real proxy in memory, without a session bus or a running collector.
    async fn collector(
        service: impl zbus::object_server::Interface,
    ) -> (zbus::Connection, KounterProxy<'static>) {
        use zbus::connection::{Builder, socket::Channel};
        let (server, client) = Channel::pair();
        let guid = zbus::Guid::generate();
        let server = Builder::authenticated_socket(server, guid.clone())
            .p2p()
            .serve_at(kounter_proto::OBJECT_PATH, service)
            .build()
            .await
            .unwrap();
        let client = Builder::authenticated_socket(client, guid)
            .p2p()
            .build()
            .await
            .unwrap();
        (server, KounterProxy::new(&client).await.unwrap())
    }

    struct TickingCollector {
        seq: u64,
    }

    #[zbus::interface(name = "io.github.iamkaf.Kounter")]
    impl TickingCollector {
        fn summary(&self) -> HashMap<String, OwnedVariant> {
            let value = if self.seq == 120 { 20u64 } else { 81 };
            HashMap::from([
                (summary::SEQ.into(), self.seq.into()),
                (summary::TICK_MS.into(), 250u32.into()),
                (summary::CPU.into(), (value as f64).into()),
                (summary::MEM_USED.into(), value.into()),
                (summary::MEM_TOTAL.into(), 100u64.into()),
            ])
        }

        fn history(&mut self, metric: &str, _seconds: u32) -> Vec<f64> {
            let mut values = vec![10., 20.];
            if self.seq == 121 {
                values.push(81.);
            } else if metric == metric::CPU {
                // The first CPU reply is from 120, all later reads are from 121.
                self.seq = 121;
            }
            values
        }

        fn per_thread_load(&self) -> Vec<f64> {
            vec![81.]
        }
    }

    #[test]
    fn restore_retries_history_that_spans_a_tick() {
        zbus::block_on(async {
            let (_server, proxy) = collector(TickingCollector { seq: 120 }).await;
            let mut data = Data::default();
            let mut want = Want {
                last_seq: Some(50),
                last_tick: Some(250),
                ..Want::default()
            };
            // Restore and then process the queued Tick for 121.
            for _ in 0..2 {
                data.apply(fetch(proxy.clone(), want.clone()).await.unwrap());
                want.last_collector = data.last_collector();
                want.last_seq = data.last_seq();
                want.last_tick = data.last_tick();
            }
            assert_eq!(data.cpu.last(5), [10., 20., 81.]);
            assert_eq!(data.mem.last(5), [10., 20., 81.]);
        });
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn sample_collector() -> (zbus::Connection, KounterProxy<'static>) {
        zbus::block_on(collector(TickingCollector { seq: 121 }))
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn fetch_graphs(proxy: &KounterProxy<'static>, mut want: Want) -> Update {
        want.disks = false;
        want.interfaces = false;
        want.processes = Processes::None;
        zbus::block_on(fetch(proxy.clone(), want)).unwrap()
    }

    #[test]
    fn even_consecutive_ticks_need_the_same_bus_owner() {
        zbus::block_on(async {
            let (_server, proxy) = collector(TickingCollector { seq: 121 }).await;
            let mut want = Want {
                last_collector: Summary::read(&proxy).await.unwrap().collector,
                last_seq: Some(120),
                last_tick: Some(250),
                ..Want::default()
            };
            let next = fetch(proxy.clone(), want.clone()).await.unwrap();
            assert!(next.history.is_none());

            // Same bus, same tick rate, but the previous sender was different.
            want.last_collector.as_mut().unwrap().owner = Some(":1.45".try_into().unwrap());
            let restarted = fetch(proxy, want).await.unwrap();
            assert!(restarted.history.is_some());
        });
    }

    fn update(seq: u64, cpu: f64, history: Option<Vec<f64>>) -> Update {
        Update {
            summary: Summary {
                seq,
                cpu,
                tick_ms: 1000,
                ..Summary::default()
            },
            history: history.map(|h| History {
                cpu: h,
                ..History::default()
            }),
            threads: vec![cpu],
            ..Update::default()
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
    fn a_disk_history_tick_does_not_replace_a_newer_mount_list() {
        let mut data = Data::default();
        let mut tick = update(1, 1.0, None);
        tick.disks = Some(Vec::new());
        data.apply_page(Update {
            filesystems: Some(vec![FilesystemInfo {
                device: "disk".into(),
                fstype: "ext4".into(),
                mounts: vec!["/".into()],
                used: 1,
                total: 2,
                available: 1,
            }]),
            ..Update::default()
        });
        data.apply(tick);
        assert_eq!(data.filesystems.as_ref().unwrap().len(), 1);
        data.apply_page(Update {
            filesystems: Some(Vec::new()),
            ..Update::default()
        });
        assert!(data.filesystems.unwrap().is_empty());
    }

    #[test]
    fn hidden_thread_graphs_drop_samples_before_a_gap() {
        let mut data = Data::default();
        let mut old = update(50, 27., None);
        old.summary.tick_ms = 5000;
        old.thread_history = Some(vec![vec![12., 27.]]);
        data.apply(old);
        let mut restored = update(75, 86., Some(vec![86.]));
        restored.summary.tick_ms = 5000;
        data.apply(restored);
        assert_eq!(data.thread_history[0].last(12), [86.]);
        assert!(!data.thread_history_full);
    }

    #[test]
    fn thread_history_follows_the_ticks() {
        let mut d = Data::default();
        d.apply(update(1, 10.0, Some(vec![])));
        d.apply(update(2, 20.0, None));
        d.apply(update(3, 30.0, None));
        assert_eq!(d.thread_history.len(), 1);
        assert_eq!(d.thread_history[0].last(5), vec![10.0, 20.0, 30.0]);
        assert!(!d.thread_history_full);
    }

    #[test]
    fn recent_readings_start_over_after_a_gap() {
        let mut r = Recent::default();
        assert!(r.begin(1));
        r.push("a", 1.0);
        assert!(!r.begin(1));
        assert!(r.begin(2));
        r.push("a", 2.0);
        assert_eq!(r.single("a").map(|s| s.last(5)), Some(vec![1.0, 2.0]));
        assert!(r.begin(5));
        r.push("a", 5.0);
        assert_eq!(r.single("a").map(|s| s.last(5)), Some(vec![5.0]));
        // Readings that skip ticks while others go on (a page left and come back to) start
        // over too, rather than join the old ones.
        r.push_pair("d", 1.0, 1.0);
        for seq in 6..9 {
            assert!(r.begin(seq));
            r.push("a", seq as f64);
        }
        r.push_pair("d", 8.0, 8.0);
        assert_eq!(r.pair("d").map(|p| p.0.last(5)), Some(vec![8.0]));
        assert_eq!(r.single("a").map(|s| s.len()), Some(4));
    }

    /// The error a reply named `name` turns into, converted the way zbus converts replies.
    pub(crate) fn error_reply(name: &str) -> zbus::Error {
        let call = zbus::Message::method_call("/", "Call")
            .destination(":1.2")
            .build(&())
            .unwrap();
        let reply = zbus::Message::error(&call.header(), name)
            .build(&("why",))
            .unwrap();
        zbus::Error::from(reply)
    }

    #[test]
    fn a_gone_process_has_no_details() {
        let reply = detail_reply(Err(error_reply("org.freedesktop.DBus.Error.InvalidArgs")));
        assert_eq!(reply.unwrap(), None);
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NoReply",
            "io.github.iamkaf.Kounter.Error",
        ] {
            assert!(detail_reply(Err(error_reply(name))).is_err(), "{name}");
        }
        let timeout = std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out");
        assert!(detail_reply(Err(timeout.into())).is_err());
    }

    #[test]
    fn only_what_an_older_collector_lacks_reads_as_empty() {
        for name in [
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.freedesktop.DBus.Error.InvalidArgs",
        ] {
            let reply: zbus::Result<Vec<u32>> = optional(Err(error_reply(name)));
            assert_eq!(reply.unwrap(), Vec::<u32>::new(), "{name}");
        }
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NoReply",
            "io.github.iamkaf.Kounter.Error",
        ] {
            assert!(
                optional::<Vec<u32>>(Err(error_reply(name))).is_err(),
                "{name}"
            );
        }
        assert_eq!(optional(Ok(vec![1u32])).unwrap(), vec![1]);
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
