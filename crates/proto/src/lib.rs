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

/// The desktop app owns this name while it runs, and serves [`APP_INTERFACE`] at
/// [`APP_OBJECT_PATH`]: its one method, `Activate()`, shows and raises the window. A second
/// copy of the app started while one runs calls it and exits.
pub const APP_BUS_NAME: &str = "io.github.iamkaf.Kounter.App";
pub const APP_OBJECT_PATH: &str = "/io/github/iamkaf/Kounter/App";
pub const APP_INTERFACE: &str = "io.github.iamkaf.Kounter.App";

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
    /// GPU load, percent. Unknown metric on a machine without a readable GPU.
    pub const GPU: &str = "gpu";
    /// Bytes per second read from storage, all disks together (see [`super::summary::DISK_READ`]).
    pub const DISK_READ: &str = "disk_read";
    /// Bytes per second written to storage, all disks together.
    pub const DISK_WRITE: &str = "disk_write";
    /// Video memory in use as a share of the installed amount.
    pub const GPU_MEMORY: &str = "gpu_mem";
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
    /// `t`: bytes of memory nothing uses at all (`MemFree`). What lies between `mem_used`
    /// and this is cache the kernel gives back when asked: `mem_total − mem_used − mem_free`.
    pub const MEM_FREE: &str = "mem_free";
    /// `t`: bytes.
    pub const SWAP_USED: &str = "swap_used";
    /// `t`: bytes.
    pub const SWAP_TOTAL: &str = "swap_total";
    /// `d`: bytes per second received over the last tick, physical interfaces only (bridges,
    /// tunnels and VPNs carry traffic that also crosses a physical interface).
    pub const NET_DOWN: &str = "net_down";
    /// `d`: bytes per second sent; see [`NET_DOWN`].
    pub const NET_UP: &str = "net_up";
    /// `d`: the fastest [`NET_DOWN`] seen on this machine, bytes per second: what a full
    /// network bar means. At least 1 MB/s, and remembered across restarts.
    pub const NET_PEAK_DOWN: &str = "net_peak_down";
    /// `d`: the fastest [`NET_UP`] seen; see [`NET_PEAK_DOWN`].
    pub const NET_PEAK_UP: &str = "net_peak_up";
    /// `d`: GPU load (3D or compute), percent. The `gpu_*` keys are present only when the
    /// collector found a GPU it can read (NVIDIA, through NVML, for now).
    pub const GPU: &str = "gpu";
    /// `s`: the GPU's model name.
    pub const GPU_NAME: &str = "gpu_name";
    /// `s`: how the GPU is read (`NVML`).
    pub const GPU_SOURCE: &str = "gpu_source";
    /// `d`: video encoder load, percent.
    pub const GPU_ENCODER: &str = "gpu_encoder";
    /// `t`: bytes of video memory in use.
    pub const GPU_MEM_USED: &str = "gpu_mem_used";
    /// `t`: bytes of video memory installed.
    pub const GPU_MEM_TOTAL: &str = "gpu_mem_total";
    /// `d`: °C.
    pub const GPU_TEMP: &str = "gpu_temp";
    /// `d`: watts.
    pub const GPU_POWER: &str = "gpu_power";
    /// `d`: the power limit in effect, watts.
    pub const GPU_POWER_LIMIT: &str = "gpu_power_limit";
    /// `d`: graphics clock, MHz.
    pub const GPU_CLOCK_MHZ: &str = "gpu_clock_mhz";
    /// `d`: fan speed, percent of its maximum (the fastest fan, if there are several).
    pub const GPU_FAN: &str = "gpu_fan";
    /// `d`: bytes per second read from storage over the last tick, whole disks only (no
    /// partitions, loop devices, RAM disks or device-mapper volumes, whose traffic also
    /// reaches a disk).
    pub const DISK_READ: &str = "disk_read";
    /// `d`: bytes per second written to storage; see [`DISK_READ`].
    pub const DISK_WRITE: &str = "disk_write";
    /// `d`: the 1-minute load average, from `/proc/loadavg`.
    pub const LOAD_1: &str = "load_1";
    /// `d`: the 5-minute load average.
    pub const LOAD_5: &str = "load_5";
    /// `d`: the 15-minute load average.
    pub const LOAD_15: &str = "load_15";
    /// `t`: seconds since boot.
    pub const UPTIME: &str = "uptime";
    /// `u`: number of processes. Present only while some client is calling `Processes()` or
    /// `ProcessDetail()`, since only then does the collector scan them.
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

/// One row of `Processes()`. D-Bus signature `(uuusydtddus)`.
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
    /// Share of the GPU's time this process kept it busy, percent; negative when the process
    /// doesn't have the GPU open (or there is no GPU the collector can read).
    pub gpu: f64,
    /// Disk read + write, bytes per second; negative when unreadable (another user's process).
    pub disk: f64,
    pub threads: u32,
    /// The desktop application the process belongs to (`org.kde.konsole`), from the systemd
    /// scope or service the desktop launched it in; empty for everything else.
    pub app: String,
}

/// One disk in `Disks()`. D-Bus signature `(ssdddt)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DiskInfo {
    /// The kernel's name for it: `nvme0n1`, `sda`.
    pub name: String,
    /// The model the drive reports (`Samsung SSD 990 PRO 2TB`); empty when unknown.
    pub model: String,
    /// Bytes per second read over the last tick.
    pub read: f64,
    /// Bytes per second written over the last tick.
    pub write: f64,
    /// Percent of the last tick the disk had requests in flight (`io_ticks`), 0 to 100.
    pub busy: f64,
    /// Capacity, bytes.
    pub size: u64,
}

/// One mounted filesystem in `Filesystems()`. D-Bus signature `(ssasttt)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct FilesystemInfo {
    /// The block device it lives on, without `/dev/`: `nvme0n1p3`, `dm-0`.
    pub device: String,
    /// `ext4`, `btrfs`, `vfat`, …
    pub fstype: String,
    /// Where it is mounted, shortest first. A btrfs volume mounted at `/` and `/home` is one
    /// filesystem with two mount points.
    pub mounts: Vec<String>,
    /// Bytes in use (total minus free, as `df` counts it).
    pub used: u64,
    /// Bytes in all.
    pub total: u64,
    /// Bytes an ordinary user can still write (`df`'s Avail). Less than `total − used` where
    /// blocks are reserved for root, as ext4 reserves 5%.
    pub available: u64,
}

impl FilesystemInfo {
    /// How full it is, 0 to 1, as `df` counts it: used against used plus available, so the
    /// blocks reserved for root count as full.
    pub fn fullness(&self) -> f64 {
        let usable = self.used.saturating_add(self.available);
        if usable == 0 {
            0.0
        } else {
            (self.used as f64 / usable as f64).clamp(0.0, 1.0)
        }
    }
}

/// One network interface in `Interfaces()`. D-Bus signature `(sssddttas)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct InterfaceInfo {
    /// `enp6s0`, `wlan0`, `tailscale0`.
    pub name: String,
    /// `wired`, `wireless` or `virtual` (no device behind it: bridges, tunnels, VPNs).
    pub kind: String,
    /// The kernel's `operstate`: `up`, `down`, `dormant`, `unknown`, …
    pub state: String,
    /// Bytes per second received over the last tick.
    pub down: f64,
    /// Bytes per second sent over the last tick.
    pub up: f64,
    /// Bytes received since the interface appeared.
    pub rx_total: u64,
    /// Bytes sent since the interface appeared.
    pub tx_total: u64,
    /// IPv4 and IPv6 addresses, without prefix length; IPv4 first.
    pub addresses: Vec<String>,
}

/// One hardware sensor in `Sensors()`. D-Bus signature `(ssssdd)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct SensorInfo {
    /// What the sensor belongs to, readable and unique per chip: `CPU (k10temp)`,
    /// `nvme0 (Samsung SSD 990 PRO 2TB)`, `nct6798`.
    pub chip: String,
    /// The sensor's label (`Tctl`, `Composite`, `fan2`).
    pub label: String,
    /// `temperature` (°C), `fan` (RPM), `power` (W), `voltage` (V) or `current` (A).
    pub kind: String,
    /// A stable identifier for the sensor, to keep its history across calls: the hwmon
    /// chip's device path and the input's file name.
    pub id: String,
    pub value: f64,
    /// The point the chip calls critical (or else its maximum), same unit; negative when it
    /// names none.
    pub high: f64,
}

/// Keys of the `ProcessDetail()` dictionary. Keys whose value the collector can't read (the
/// I/O counters and PSS of another user's process) are missing.
pub mod detail {
    /// `u`
    pub const PID: &str = "pid";
    /// `u`
    pub const PPID: &str = "ppid";
    /// `s`: the parent's name.
    pub const PARENT_NAME: &str = "parent_name";
    /// `u`
    pub const UID: &str = "uid";
    /// `s`: the owner's user name.
    pub const USER: &str = "user";
    /// `s`
    pub const NAME: &str = "name";
    /// `s`: arguments separated by spaces.
    pub const CMDLINE: &str = "cmdline";
    /// `s`: see [`ProcessInfo::app`](super::ProcessInfo::app).
    pub const APP: &str = "app";
    /// `y`: kernel state letter.
    pub const STATE: &str = "state";
    /// `i`
    pub const NICE: &str = "nice";
    /// `u`
    pub const THREADS: &str = "threads";
    /// `au`: the thread IDs, for changing the priority of every thread.
    pub const TIDS: &str = "tids";
    /// `t`: seconds since the Unix epoch.
    pub const START_TIME: &str = "start_time";
    /// `d`: percent of the whole machine.
    pub const CPU: &str = "cpu";
    /// `ad`: CPU use over the last 60 seconds, oldest first, from when it was first asked for.
    pub const CPU_HISTORY: &str = "cpu_history";
    /// `t`: private resident memory, bytes (as in `Processes()`).
    pub const MEMORY: &str = "memory";
    /// `d`: GPU load, percent. Missing when the process doesn't have the GPU open.
    pub const GPU: &str = "gpu";
    /// `t`: bytes of video memory, when the driver reports it.
    pub const GPU_MEMORY: &str = "gpu_memory";
    /// `t`: proportional set size, bytes, from `smaps_rollup`.
    pub const PSS: &str = "pss";
    /// `d`: bytes per second read from storage.
    pub const READ: &str = "read";
    /// `d`: bytes per second written to storage.
    pub const WRITE: &str = "write";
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

    /// The last 60 seconds of a metric, brought down to at most `points` values: each the
    /// largest in its bucket, so a one-tick spike still shows. Buckets start at fixed
    /// positions in the collector's sequence, so the values don't shift from tick to tick.
    async fn sparkline(&self, metric: &str, points: u32) -> zbus::Result<Vec<f64>>;

    /// Latest load of each hardware thread, percent.
    async fn per_thread_load(&self) -> zbus::Result<Vec<f64>>;

    /// Latest load of each physical core, percent: the average of its threads. Cores are in
    /// the order of their first thread.
    async fn per_core_load(&self) -> zbus::Result<Vec<f64>>;

    /// Processes matching `filter` (case-insensitive, name or command line, or the PID when it
    /// is a number; empty matches all),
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

    /// More about one process; see [`detail`] for the keys. Fails with `InvalidArgs` when no
    /// such process exists. Calling it keeps a 60-second CPU history of the process (for as
    /// long as calls keep coming, at least every 10 seconds) and keeps processes scanned.
    async fn process_detail(&self, pid: u32) -> zbus::Result<HashMap<String, OwnedVariant>>;

    /// Each disk, as of the last sample: whole disks only (see [`summary::DISK_READ`]).
    async fn disks(&self) -> zbus::Result<Vec<DiskInfo>>;

    /// Mounted filesystems backed by a block device, one entry per device. Read when called.
    async fn filesystems(&self) -> zbus::Result<Vec<FilesystemInfo>>;

    /// Network interfaces as of the last sample, except loopback; addresses are read when
    /// called. Physical interfaces first.
    async fn interfaces(&self) -> zbus::Result<Vec<InterfaceInfo>>;

    /// Every temperature, fan, power, voltage and current sensor the kernel's hwmon drivers
    /// expose, plus the GPU's (from NVML), read when called. Sorted by chip, then label.
    async fn sensors(&self) -> zbus::Result<Vec<SensorInfo>>;

    /// Sample every `ms` milliseconds (250 to 5000) from now on, and remember it across
    /// restarts. Returns the interval in effect. The hour of history is re-timed to the new
    /// interval (each new sample the largest of the old ones it covers), so `History` keeps
    /// one value per tick at the new rate.
    async fn set_tick(&self, ms: u32) -> zbus::Result<u32>;

    /// Raise the desktop app's window, or start the app if it isn't running.
    async fn show_app(&self) -> zbus::Result<()>;

    /// Emitted after each sample.
    #[zbus(signal)]
    fn tick(&self, seq: u64) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullness_counts_reserved_blocks_as_full() {
        // 100 GiB of ext4 with 5% reserved, 76 GiB used: df says 80%, not 76%.
        let gib = 1 << 30;
        let fs = FilesystemInfo {
            device: "sda1".into(),
            fstype: "ext4".into(),
            mounts: vec!["/".into()],
            used: 76 * gib,
            total: 100 * gib,
            available: 19 * gib,
        };
        assert!((fs.fullness() - 0.8).abs() < 1e-9);
        assert_eq!(
            FilesystemInfo {
                used: 0,
                available: 0,
                ..fs
            }
            .fullness(),
            0.0
        );
    }
}
