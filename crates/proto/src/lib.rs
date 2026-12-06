//! Types and the D-Bus interface shared by the Kounter collector and its clients.
//!
//! Payloads stay simple D-Bus types (`a{sv}`, `ad`, plain structs) so the Plasma widgets can
//! read them from QML without a compiled plugin.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::{OwnedVariant, Type, proxy};

pub const BUS_NAME: &str = "io.github.iamkaf.Kounter";
pub const OBJECT_PATH: &str = "/io/github/iamkaf/Kounter";
pub const INTERFACE: &str = "io.github.iamkaf.Kounter";

/// Metric names accepted by `History` and `Sparkline`.
pub mod metric {
    /// Total CPU load.
    pub const CPU: &str = "cpu";
    /// Prefix for one hardware thread's load: `cpu0`, `cpu1`, …
    pub const CPU_THREAD_PREFIX: &str = "cpu";
    /// Memory in use (MemTotal − MemAvailable) as a share of MemTotal.
    pub const MEMORY: &str = "mem";
    /// Swap in use as a share of SwapTotal (0 when there is no swap).
    pub const SWAP: &str = "swap";
    /// Bytes per second received, all physical network interfaces together.
    pub const NET_DOWN: &str = "net_down";
    /// Bytes per second sent, all physical network interfaces together.
    pub const NET_UP: &str = "net_up";
}

/// Keys of the `Summary()` dictionary. A key is missing when the value is unavailable on this
/// machine (no temperature sensor, no cpufreq, …).
pub mod summary {
    /// `t`: increases by one after every sample.
    pub const SEQ: &str = "seq";
    /// `u`: sampling interval in milliseconds.
    pub const TICK_MS: &str = "tick_ms";
    /// `d`: total CPU load, percent.
    pub const CPU: &str = "cpu";
    /// `u`: number of hardware threads.
    pub const CPU_THREADS: &str = "cpu_threads";
    /// `u`: number of physical cores.
    pub const CPU_CORES: &str = "cpu_cores";
    /// `d`: average current frequency across threads, MHz.
    pub const CPU_FREQ_MHZ: &str = "cpu_freq_mhz";
    /// `d`: highest current frequency of any thread, MHz.
    pub const CPU_FREQ_MAX_MHZ: &str = "cpu_freq_max_mhz";
    /// `d`: CPU package temperature, °C.
    pub const CPU_TEMP: &str = "cpu_temp";
    /// `s`: CPU model name.
    pub const CPU_MODEL: &str = "cpu_model";
    /// `t`: bytes.
    pub const MEM_USED: &str = "mem_used";
    /// `t`: bytes.
    pub const MEM_TOTAL: &str = "mem_total";
    /// `t`: bytes.
    pub const SWAP_USED: &str = "swap_used";
    /// `t`: bytes.
    pub const SWAP_TOTAL: &str = "swap_total";
    /// `d`: bytes per second received over the last tick, physical interfaces only (bridges,
    /// tunnels and VPNs carry traffic that also crosses a physical interface).
    pub const NET_DOWN: &str = "net_down";
    /// `d`: bytes per second sent; see [`NET_DOWN`].
    pub const NET_UP: &str = "net_up";
    /// `u`: number of processes. Present only while some client is calling `Processes()`,
    /// since only then does the collector scan them.
    pub const PROCESSES: &str = "processes";
    /// `u`: number of threads across all processes. Present when `processes` is.
    pub const THREADS: &str = "threads";
    /// `d`: the collector's own CPU use, percent of the whole machine.
    pub const COLLECTOR_CPU: &str = "collector_cpu";
    /// `t`: the collector's own resident memory, bytes.
    pub const COLLECTOR_RSS: &str = "collector_rss";
    /// `u`: seconds of history the collector keeps.
    pub const HISTORY_SECONDS: &str = "history_seconds";
}

/// One row of `Processes()`. D-Bus signature `(uuusydtddu)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub name: String,
    /// Kernel state letter from `/proc/[pid]/stat` (`R`, `S`, `T`, …).
    pub state: u8,
    /// Percent of the whole machine (all threads together make 100).
    pub cpu: f64,
    /// Private resident memory (resident − shared), bytes.
    pub memory: u64,
    /// GPU utilization, percent; negative when unknown.
    pub gpu: f64,
    /// Disk read + write, bytes per second; negative when unreadable (another user's process).
    pub disk: f64,
    pub threads: u32,
}

/// Sort keys accepted by `Processes()`. Numeric keys sort descending, `name` and `pid` ascending.
pub mod sort {
    pub const CPU: &str = "cpu";
    pub const MEMORY: &str = "memory";
    pub const GPU: &str = "gpu";
    pub const DISK: &str = "disk";
    pub const THREADS: &str = "threads";
    pub const PID: &str = "pid";
    pub const NAME: &str = "name";
}

#[proxy(
    interface = "io.github.iamkaf.Kounter",
    default_service = "io.github.iamkaf.Kounter",
    default_path = "/io/github/iamkaf/Kounter"
)]
pub trait Kounter {
    /// Latest values; see [`summary`] for the keys.
    async fn summary(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;

    /// Up to `seconds` of a metric's history, oldest first, one value per tick.
    async fn history(&self, metric: &str, seconds: u32) -> zbus::Result<Vec<f64>>;

    /// The last 60 seconds of a metric, averaged down to at most `points` values.
    async fn sparkline(&self, metric: &str, points: u32) -> zbus::Result<Vec<f64>>;

    /// Latest load of each hardware thread, percent.
    async fn per_thread_load(&self) -> zbus::Result<Vec<f64>>;

    /// Processes matching `filter` (case-insensitive, name or command line; empty matches all),
    /// sorted by `sort` (see [`sort`]), at most `limit` of them (0 for all).
    ///
    /// The collector scans processes only while clients keep calling this (at least every
    /// 10 seconds). The first call after a quiet spell reports 0% CPU for every process, as
    /// there is no earlier scan to measure against; the next tick fills it in.
    async fn processes(
        &self,
        sort: &str,
        filter: &str,
        limit: u32,
    ) -> zbus::Result<Vec<ProcessInfo>>;

    /// Emitted after each sample.
    #[zbus(signal)]
    fn tick(&self, seq: u64) -> zbus::Result<()>;
}
