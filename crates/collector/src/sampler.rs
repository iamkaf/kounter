use crate::files::{ProcDir, SysFile, pread_pid, read_into};
use crate::gpu::{self, Gpu, ProcUse, Reading};
use crate::history::Ring;
use crate::hwmon;
use crate::parse::{self, CpuTimes, DiskStats, MemInfo};
use kounter_proto::{
    DiskInfo, FilesystemInfo, InterfaceInfo, ProcessInfo, SensorInfo, detail, metric, sort, summary,
};
use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr};
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};
use zbus::{OwnedVariant, Str};

pub const HISTORY: Duration = Duration::from_secs(3600);
pub const SPARKLINE: Duration = Duration::from_secs(60);
pub const MIN_TICK: Duration = Duration::from_millis(250);
pub const MAX_TICK: Duration = Duration::from_secs(5);
/// Processes are only scanned while some client has asked for them this recently (or within
/// three ticks, whichever is longer). Scanning is most of the collector's cost, and the panel
/// widgets never need it.
pub const PROCESS_DEMAND: Duration = Duration::from_secs(10);

/// What a full network bar means before the collector has seen anything faster: low, so a
/// slow line still fills it, and the first big download raises it.
pub const NET_PEAK_FLOOR: f64 = 1e6;

/// The longest name the kernel keeps in `comm`; longer names are cut to this.
const COMM_MAX: usize = 15;

/// For this long after a process starts, re-read its cgroup each scan: a desktop launcher
/// forks the app first and moves it into the app's systemd scope a moment later.
const CGROUP_SETTLE_SECS: f64 = 5.0;

/// What the collector remembers about one process between ticks.
#[derive(Debug)]
struct Proc {
    /// With the PID, tells this process apart from a later one that reuses the PID.
    start_time: u64,
    /// Generation of the last tick that saw the process.
    seen: u64,
    ppid: u32,
    uid: u32,
    /// `comm` as the stat file gave it when `name` and `cmdline` were read.
    comm: Box<[u8]>,
    name: String,
    cmdline: String,
    kernel_thread: bool,
    /// See [`ProcessInfo::app`].
    app: String,
    /// The process is old enough that its cgroup won't change any more.
    app_settled: bool,
    state: u8,
    nice: i32,
    threads: u32,
    cpu_ticks: u64,
    cpu: f64,
    memory: u64,
    /// Resident pages and minor faults at the last successful statm read.
    memory_sample: Option<(u64, u64)>,
    /// `/proc/[pid]/{stat,statm,io}`, kept open between ticks: re-reading an open file from
    /// offset 0 costs a fraction of opening it again. Once the process exits, reads fail with
    /// ESRCH, even if its PID has been reused.
    stat: Option<File>,
    statm: Option<File>,
    io: Option<File>,
    /// Bytes read and written at the last tick; `None` before the first read.
    io_bytes: Option<(u64, u64)>,
    /// `/proc/[pid]/io` is only readable for our own processes; stop trying once refused.
    io_denied: bool,
    /// Bytes per second over the last tick.
    read: f64,
    write: f64,
}

/// A process some client asked `ProcessDetail` about: it gets a short CPU history.
struct Watch {
    start_time: u64,
    cpu: Ring,
    asked: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownSort;

/// What [`Collector::process_detail`] leaves to be read without the collector's lock: the
/// thread IDs and, for the user's own processes, PSS. Reading `smaps_rollup` walks every
/// mapping and takes 10–20 ms on a large process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailExtras {
    pub pid: u32,
    pub start_time: u64,
    /// The process is the user's, so its PSS can be read.
    pub own: bool,
}

/// PSS changes slowly; reading it every tick would cost more than everything else the
/// details pane needs.
const PSS_FRESH: Duration = Duration::from_secs(5);

/// The last PSS read, for one process at a time (the one whose details are open).
#[derive(Debug, Default)]
pub struct PssCache {
    last: Option<((u32, u64), Instant, Option<u64>)>,
}

impl DetailExtras {
    /// Add the thread IDs and PSS to `m`, reading PSS at most every [`PSS_FRESH`].
    pub fn read(&self, cache: &mut PssCache, now: Instant, m: &mut HashMap<String, OwnedVariant>) {
        let key = (self.pid, self.start_time);
        if self.own {
            let pss = match cache.last {
                Some((k, at, pss)) if k == key && now.duration_since(at) < PSS_FRESH => pss,
                _ => {
                    let mut buf = Vec::new();
                    let pss = read_into(&format!("/proc/{}/smaps_rollup", self.pid), &mut buf)
                        .ok()
                        .and_then(|()| parse::smaps_pss(&buf));
                    cache.last = Some((key, now, pss));
                    pss
                }
            };
            if let Some(pss) = pss {
                m.insert(detail::PSS.to_owned(), pss.into());
            }
        }
        let tids: Vec<u32> = std::fs::read_dir(format!("/proc/{}/task", self.pid))
            .map(|dir| {
                dir.flatten()
                    .filter_map(|e| e.file_name().to_str()?.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        m.insert(detail::TIDS.to_owned(), variant(tids));
    }
}

/// A network interface as of the last sample.
struct NetIf {
    name: Box<[u8]>,
    /// [`WIRED`], [`WIRELESS`] or [`VIRTUAL`], decided when the interface first appears.
    kind: &'static str,
    rx: u64,
    tx: u64,
    /// Bytes per second over the last tick.
    down: f64,
    up: f64,
    /// The `seq` of the sample that last listed it.
    seen: u64,
}

const WIRED: &str = "wired";
const WIRELESS: &str = "wireless";
const VIRTUAL: &str = "virtual";

impl NetIf {
    /// Backed by a device. Only these count towards the totals: traffic through a bridge,
    /// tunnel or VPN also crosses a physical interface, and counting both would count it twice.
    fn physical(&self) -> bool {
        self.kind != VIRTUAL
    }
}

/// A device in `/proc/diskstats` as of the last sample.
struct Disk {
    name: Box<[u8]>,
    /// A whole disk (see [`whole_disk`]). Partitions and virtual block devices are kept only
    /// so they aren't looked up again every tick.
    whole: bool,
    model: String,
    stats: DiskStats,
    /// Bytes per second over the last tick.
    read: f64,
    write: f64,
    /// Percent of the last tick with requests in flight.
    busy: f64,
    /// The `seq` of the sample that last listed it.
    seen: u64,
}

pub struct Collector {
    tick: Duration,
    page_size: u64,
    /// Jiffies per second (`USER_HZ`).
    clk_tck: f64,
    euid: u32,
    /// When the system booted, seconds since the epoch.
    boot_time: Option<u64>,
    /// User names by uid.
    users: HashMap<u32, String>,
    cpu_model: Option<String>,
    cpu_cores: Option<u32>,

    stat: Option<SysFile>,
    meminfo: Option<SysFile>,
    freq: Vec<SysFile>,
    temp: Option<SysFile>,
    net_dev: Option<SysFile>,
    diskstats: Option<SysFile>,
    loadavg: Option<SysFile>,

    total: CpuTimes,
    prev_total: CpuTimes,
    threads: Vec<CpuTimes>,
    prev_threads: Vec<CpuTimes>,
    last_sample: Option<Instant>,
    seq: u64,

    cpu: f64,
    thread_load: Vec<f64>,
    /// The hardware threads of each physical core, in order of their first thread; looked up
    /// in `/sys` whenever the number of threads changes.
    cores: Vec<Vec<usize>>,
    freq_avg_mhz: Option<f64>,
    freq_max_mhz: Option<f64>,
    temp_c: Option<f64>,
    mem: MemInfo,
    net_ifs: Vec<NetIf>,
    /// Bytes per second over the last tick, physical interfaces only.
    net_down: f64,
    net_up: f64,
    /// The fastest `net_down` and `net_up` seen on this machine, kept across restarts by
    /// whoever calls [`Collector::set_net_peak`].
    net_peak: (f64, f64),
    disks: Vec<Disk>,
    /// Bytes per second over the last tick, whole disks only.
    disk_read: f64,
    disk_write: f64,
    load: Option<[f64; 3]>,

    /// `None` without a GPU we can read.
    gpu: Option<Box<dyn Gpu>>,
    gpu_now: Reading,
    /// Processes with the GPU open, as of the last process scan.
    gpu_procs: HashMap<u32, ProcUse>,

    /// The collector's own `/proc/self/stat`, and what it said last tick.
    self_stat: Option<SysFile>,
    self_ticks: Option<u64>,
    self_cpu: f64,
    self_rss: u64,

    proc_dir: Option<ProcDir>,
    /// PIDs listed this scan; kept to reuse the allocation.
    pids: Vec<u32>,
    procs: HashMap<u32, Proc>,
    watched: HashMap<u32, Watch>,
    /// When a client last called `processes`.
    process_demand: Option<Instant>,
    /// When processes were last scanned; `None` while nobody wants them.
    last_proc_scan: Option<Instant>,
    generation: u64,
    process_count: u32,
    thread_count: u32,

    hist_cpu: Ring,
    hist_threads: Vec<Ring>,
    hist_mem: Ring,
    hist_swap: Ring,
    hist_net_down: Ring,
    hist_net_up: Ring,
    hist_disk_read: Ring,
    hist_disk_write: Ring,
    hist_gpu: Ring,
    hist_gpu_mem: Ring,

    /// Scratch space reused for every per-process path and file read.
    path: String,
    buf: Vec<u8>,
}

impl Collector {
    pub fn new(tick: Duration) -> Self {
        let tick = tick.clamp(MIN_TICK, MAX_TICK);
        // SAFETY: sysconf has no preconditions.
        let page_size = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);
        let mut buf = Vec::with_capacity(4096);
        let cpuinfo = read_into("/proc/cpuinfo", &mut buf).is_ok();
        let cpu_model = cpuinfo
            .then(|| parse::cpu_model(&buf).map(str::to_owned))
            .flatten();
        let cpu_cores = cpuinfo.then(|| parse::cpu_cores(&buf)).flatten();
        let boot_time = read_into("/proc/stat", &mut buf)
            .ok()
            .and_then(|()| parse::boot_time(&buf));
        let capacity = samples_in(HISTORY, tick);
        Self {
            tick,
            page_size,
            // SAFETY: sysconf has no preconditions.
            clk_tck: match unsafe { libc::sysconf(libc::_SC_CLK_TCK) } {
                n if n > 0 => n as f64,
                _ => 100.0,
            },
            // SAFETY: geteuid has no preconditions and cannot fail.
            euid: unsafe { libc::geteuid() },
            boot_time,
            users: HashMap::new(),
            cpu_model,
            cpu_cores,
            stat: SysFile::open("/proc/stat").ok(),
            meminfo: SysFile::open("/proc/meminfo").ok(),
            freq: open_cpufreq(),
            temp: open_cpu_temp(),
            net_dev: SysFile::open("/proc/net/dev").ok(),
            diskstats: SysFile::open("/proc/diskstats").ok(),
            loadavg: SysFile::open("/proc/loadavg").ok(),
            total: CpuTimes::default(),
            prev_total: CpuTimes::default(),
            threads: Vec::new(),
            prev_threads: Vec::new(),
            last_sample: None,
            seq: 0,
            cpu: 0.0,
            thread_load: Vec::new(),
            cores: Vec::new(),
            freq_avg_mhz: None,
            freq_max_mhz: None,
            temp_c: None,
            mem: MemInfo::default(),
            net_ifs: Vec::new(),
            net_down: 0.0,
            net_up: 0.0,
            net_peak: (NET_PEAK_FLOOR, NET_PEAK_FLOOR),
            disks: Vec::new(),
            disk_read: 0.0,
            disk_write: 0.0,
            load: None,
            gpu: gpu::open(),
            gpu_now: Reading::default(),
            gpu_procs: HashMap::new(),
            self_stat: SysFile::open("/proc/self/stat").ok(),
            self_ticks: None,
            self_cpu: 0.0,
            self_rss: 0,
            proc_dir: ProcDir::open().ok(),
            pids: Vec::new(),
            procs: HashMap::new(),
            watched: HashMap::new(),
            process_demand: None,
            last_proc_scan: None,
            generation: 0,
            process_count: 0,
            thread_count: 0,
            hist_cpu: Ring::new(capacity),
            hist_threads: Vec::new(),
            hist_mem: Ring::new(capacity),
            hist_swap: Ring::new(capacity),
            hist_net_down: Ring::new(capacity),
            hist_net_up: Ring::new(capacity),
            hist_disk_read: Ring::new(capacity),
            hist_disk_write: Ring::new(capacity),
            hist_gpu: Ring::new(capacity),
            hist_gpu_mem: Ring::new(capacity),
            path: String::with_capacity(64),
            buf,
        }
    }

    pub fn tick(&self) -> Duration {
        self.tick
    }

    /// Sample every `tick` from now on (clamped to 250 ms – 5 s). The history keeps an hour:
    /// its samples are re-timed to the new rate, so they still cover the time they did and
    /// clients can draw them on the new rate's time scale.
    pub fn set_tick(&mut self, tick: Duration) -> Duration {
        let tick = tick.clamp(MIN_TICK, MAX_TICK);
        if tick == self.tick {
            return tick;
        }
        let old = self.tick;
        self.tick = tick;
        let capacity = samples_in(HISTORY, tick);
        for ring in [
            &mut self.hist_cpu,
            &mut self.hist_mem,
            &mut self.hist_swap,
            &mut self.hist_net_down,
            &mut self.hist_net_up,
            &mut self.hist_disk_read,
            &mut self.hist_disk_write,
            &mut self.hist_gpu,
            &mut self.hist_gpu_mem,
        ] {
            ring.resample(old, tick, capacity);
        }
        for ring in &mut self.hist_threads {
            ring.resample(old, tick, capacity);
        }
        let watch = samples_in(SPARKLINE, tick);
        for w in self.watched.values_mut() {
            w.cpu.resample(old, tick, watch);
        }
        tick
    }

    /// The fastest download and upload seen, bytes per second.
    pub fn net_peak(&self) -> (f64, f64) {
        self.net_peak
    }

    /// Start from peaks seen before (by an earlier run); they only ever rise from here.
    pub fn set_net_peak(&mut self, (down, up): (f64, f64)) {
        let valid = |v: f64| if v.is_finite() { v } else { 0.0 };
        self.net_peak.0 = self.net_peak.0.max(valid(down));
        self.net_peak.1 = self.net_peak.1.max(valid(up));
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn sample(&mut self) {
        let now = Instant::now();
        let dt = self.last_sample.map(|t| now.duration_since(t));
        self.sample_cpu();
        self.sample_memory();
        self.sample_sensors();
        self.sample_network(dt);
        self.sample_disks(dt);
        self.load = self
            .loadavg
            .as_mut()
            .and_then(|f| parse::loadavg(f.read().ok()?));
        if let Some(gpu) = &mut self.gpu {
            self.gpu_now = gpu.read();
        }
        self.sample_self(dt);
        if self.wants_processes(now) {
            self.scan_processes(now);
        } else if self.last_proc_scan.take().is_some() {
            // Nobody has asked for a while: let go of the open files and the memory.
            self.procs = HashMap::new();
            self.watched = HashMap::new();
            self.gpu_procs = HashMap::new();
        }
        // The first sample has nothing to take a difference from, so its loads mean nothing.
        if dt.is_some() {
            self.record_history();
        }
        self.last_sample = Some(now);
        self.seq += 1;
    }

    fn sample_cpu(&mut self) {
        self.prev_total = self.total;
        self.prev_threads.clone_from(&self.threads);
        let Some(stat) = &mut self.stat else { return };
        let Ok(buf) = stat.read() else { return };
        if parse::proc_stat(buf, &mut self.total, &mut self.threads).is_none() {
            return;
        }
        self.cpu = self.total.load_since(&self.prev_total);
        if self.thread_load.len() != self.threads.len() {
            self.cores = core_groups(self.threads.len());
        }
        self.thread_load.resize(self.threads.len(), 0.0);
        for (i, load) in self.thread_load.iter_mut().enumerate() {
            let prev = self.prev_threads.get(i).copied().unwrap_or_default();
            *load = self.threads[i].load_since(&prev);
        }
    }

    fn sample_memory(&mut self) {
        let Some(file) = &mut self.meminfo else {
            return;
        };
        if let Some(m) = file.read().ok().and_then(parse::meminfo) {
            self.mem = m;
        }
    }

    fn sample_sensors(&mut self) {
        let (mut sum, mut max, mut n) = (0u64, 0u64, 0u64);
        for f in &mut self.freq {
            if let Some(khz) = f.read().ok().and_then(parse::single_u64) {
                sum += khz;
                max = max.max(khz);
                n += 1;
            }
        }
        (self.freq_avg_mhz, self.freq_max_mhz) = if n > 0 {
            (
                Some(sum as f64 / n as f64 / 1000.0),
                Some(max as f64 / 1000.0),
            )
        } else {
            (None, None)
        };
        self.temp_c = self
            .temp
            .as_mut()
            .and_then(|f| f.read().ok().and_then(parse::single_u64))
            .map(|milli| milli as f64 / 1000.0);
    }

    fn sample_network(&mut self, dt: Option<Duration>) {
        let Some(buf) = self.net_dev.as_mut().and_then(|f| f.read().ok()) else {
            return;
        };
        let seq = self.seq;
        let secs = dt.filter(|dt| !dt.is_zero()).map(|dt| dt.as_secs_f64());
        let (mut rx_delta, mut tx_delta) = (0u64, 0u64);
        for (name, rx, tx) in parse::net_dev(buf) {
            let Some(n) = self.net_ifs.iter_mut().find(|n| *n.name == *name) else {
                // New interface (rare): look up once what backs it.
                self.net_ifs.push(NetIf {
                    name: name.into(),
                    kind: interface_kind(name),
                    rx,
                    tx,
                    down: 0.0,
                    up: 0.0,
                    seen: seq,
                });
                continue;
            };
            // Only an interface also listed last sample has a delta; one that went away and
            // came back starts over from its new counters.
            let (rx_d, tx_d) = if n.seen + 1 == seq {
                (rx.saturating_sub(n.rx), tx.saturating_sub(n.tx))
            } else {
                (0, 0)
            };
            (n.down, n.up) = secs.map_or((0.0, 0.0), |s| (rx_d as f64 / s, tx_d as f64 / s));
            if n.physical() {
                rx_delta += rx_d;
                tx_delta += tx_d;
            }
            (n.rx, n.tx, n.seen) = (rx, tx, seq);
        }
        self.net_ifs.retain(|n| n.seen == seq);
        if let Some(dt) = dt.filter(|dt| !dt.is_zero()) {
            self.net_down = rx_delta as f64 / dt.as_secs_f64();
            self.net_up = tx_delta as f64 / dt.as_secs_f64();
            self.net_peak.0 = self.net_peak.0.max(self.net_down);
            self.net_peak.1 = self.net_peak.1.max(self.net_up);
        }
    }

    fn sample_disks(&mut self, dt: Option<Duration>) {
        let Some(buf) = self.diskstats.as_mut().and_then(|f| f.read().ok()) else {
            return;
        };
        let seq = self.seq;
        let secs = dt.filter(|dt| !dt.is_zero()).map(|dt| dt.as_secs_f64());
        let (mut read, mut write) = (0.0, 0.0);
        for (name, stats) in parse::diskstats(buf) {
            let Some(d) = self.disks.iter_mut().find(|d| *d.name == *name) else {
                // New device (rare): look up once whether it is a whole disk, and its model.
                let disk = std::str::from_utf8(name).ok().filter(|n| whole_disk(n));
                let model = disk
                    .and_then(|n| {
                        std::fs::read_to_string(format!("/sys/block/{n}/device/model")).ok()
                    })
                    .map(|m| m.trim().to_owned())
                    .unwrap_or_default();
                self.disks.push(Disk {
                    name: name.into(),
                    whole: disk.is_some(),
                    model,
                    stats,
                    read: 0.0,
                    write: 0.0,
                    busy: 0.0,
                    seen: seq,
                });
                continue;
            };
            if d.whole {
                (d.read, d.write, d.busy) = match secs {
                    Some(s) if d.seen + 1 == seq => {
                        let delta = |now: u64, before: u64| now.saturating_sub(before) as f64;
                        let p = &d.stats;
                        (
                            delta(stats.sectors_read, p.sectors_read) * 512.0 / s,
                            delta(stats.sectors_written, p.sectors_written) * 512.0 / s,
                            (delta(stats.io_ticks, p.io_ticks) / 10.0 / s).min(100.0),
                        )
                    }
                    _ => (0.0, 0.0, 0.0),
                };
                read += d.read;
                write += d.write;
            }
            (d.stats, d.seen) = (stats, seq);
        }
        self.disks.retain(|d| d.seen == seq);
        if secs.is_some() {
            (self.disk_read, self.disk_write) = (read, write);
        }
    }

    /// Percent of the whole machine for `ticks` of CPU time used over `dt`.
    fn ticks_to_percent(&self, dt: Duration) -> f64 {
        let threads = self.thread_load.len().max(1) as f64;
        100.0 / (dt.as_secs_f64() * self.clk_tck * threads)
    }

    fn sample_self(&mut self, dt: Option<Duration>) {
        let scale = dt.map(|dt| self.ticks_to_percent(dt));
        let Some(file) = &mut self.self_stat else {
            return;
        };
        let Some(st) = file.read().ok().and_then(parse::pid_stat) else {
            return;
        };
        if let (Some(prev), Some(scale)) = (self.self_ticks, scale) {
            self.self_cpu = (st.cpu_ticks.saturating_sub(prev) as f64 * scale).min(100.0);
        }
        self.self_ticks = Some(st.cpu_ticks);
        self.self_rss = st.rss_pages * self.page_size;
    }

    fn wants_processes(&self, now: Instant) -> bool {
        let window = PROCESS_DEMAND.max(self.tick * 3);
        self.process_demand
            .is_some_and(|t| now.duration_since(t) < window)
    }

    fn scan_processes(&mut self, now: Instant) {
        let dt = self.last_proc_scan.map(|t| now.duration_since(t));
        self.last_proc_scan = Some(now);
        self.generation += 1;
        let mut pids = std::mem::take(&mut self.pids);
        if let Some(dir) = &mut self.proc_dir
            && dir.pids(&mut pids).is_err()
        {
            pids.clear();
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.processes(&mut self.gpu_procs);
        }
        let (mut processes, mut threads) = (0, 0);
        let uptime = uptime_secs();
        for &pid in &pids {
            if let Some(n) = self.sample_process(pid, dt, uptime) {
                processes += 1;
                threads += n;
            }
        }
        self.pids = pids;
        let generation = self.generation;
        self.procs.retain(|_, p| p.seen == generation);
        let window = PROCESS_DEMAND.max(self.tick * 3);
        let procs = &self.procs;
        self.watched.retain(|pid, w| {
            let Some(p) = procs.get(pid).filter(|p| p.start_time == w.start_time) else {
                return false;
            };
            w.cpu.push(p.cpu);
            now.duration_since(w.asked) < window
        });
        self.process_count = processes;
        self.thread_count = threads;
    }

    /// Refresh one process. Returns its thread count, or `None` if it exited.
    fn sample_process(&mut self, pid: u32, dt: Option<Duration>, uptime: f64) -> Option<u32> {
        // Re-read the stat file of the process we knew under this PID. If that fails, the
        // process is gone and the PID may already belong to a new one, so open it afresh.
        let held = match self.procs.get(&pid).and_then(|p| p.stat.as_ref()) {
            Some(f) => pread_pid(f, &mut self.buf).ok().filter(|&n| n > 0),
            None => None,
        };
        let mut fresh = None;
        let n = match held {
            Some(n) => n,
            None => {
                set_path(&mut self.path, pid, "stat");
                let f = File::open(&self.path).ok()?;
                let n = pread_pid(&f, &mut self.buf).ok()?;
                fresh = Some(f);
                n
            }
        };
        let st = parse::pid_stat(&self.buf[..n])?;
        let prev = self
            .procs
            .get(&pid)
            .filter(|p| p.start_time == st.start_time);
        let known = prev.is_some();
        // `exec` keeps the PID and start time but changes `comm`; when `comm` changes, re-read
        // what `exec` can change (prctl's PR_SET_NAME changes it too, and re-reading then does
        // no harm). An exec into a program with the same `comm` goes unnoticed. Kernel threads
        // never exec, though a kworker's `comm` changes with the work it does.
        let comm = match prev {
            Some(p) if p.kernel_thread || *p.comm == *st.comm => None,
            _ => Some(Box::<[u8]>::from(st.comm)),
        };
        let parse::PidStat {
            state,
            ppid,
            flags,
            cpu_ticks,
            nice,
            threads,
            start_time,
            rss_pages,
            minflt,
            ..
        } = st;
        if let Some(comm) = comm {
            if !known {
                let kernel_thread = flags & parse::PF_KTHREAD != 0;
                self.procs.insert(pid, Proc::new(start_time, kernel_thread));
            }
            // A known process keeps its open files and its CPU and I/O baselines.
            let p = self.procs.get_mut(&pid)?;
            p.comm = comm;
            // Gone meanwhile: left unseen, so the end of the scan drops it.
            p.read_exec(pid, &mut self.path, &mut self.buf, self.euid)?;
        }
        let scale = dt
            .filter(|dt| !dt.is_zero())
            .map(|dt| self.ticks_to_percent(dt));
        let p = self.procs.get_mut(&pid)?;
        if fresh.is_some() {
            p.stat = fresh;
        }
        p.seen = self.generation;
        p.ppid = ppid;
        p.state = state;
        p.nice = nice;
        p.threads = threads;
        // A job born since the last scan started with zero CPU and I/O counters.
        // Otherwise a job lasting just one scan would always appear idle. Don't
        // charge an older job's lifetime usage when we have no previous sample.
        let born_since_scan = !known
            && dt.is_some_and(|dt| start_time as f64 / self.clk_tck >= uptime - dt.as_secs_f64());
        p.cpu = match scale {
            Some(scale) if known || born_since_scan => {
                (cpu_ticks.saturating_sub(p.cpu_ticks) as f64 * scale).min(100.0)
            }
            _ => 0.0,
        };
        p.cpu_ticks = cpu_ticks;
        if !p.app_settled {
            set_path(&mut self.path, pid, "cgroup");
            if read_into(&self.path, &mut self.buf).is_ok() {
                p.app = parse::cgroup_app(&self.buf).unwrap_or_default();
            }
            p.app_settled = uptime - start_time as f64 / self.clk_tck > CGROUP_SETTLE_SECS;
        }

        // Kernel threads have no memory of their own, and their I/O is root's to read.
        if p.kernel_thread {
            return Some(threads);
        }
        // A copy-on-write fault can replace a shared page with a private one at fixed RSS.
        // Keep skipping statm for idle processes. Retry a failed read on the next scan.
        if p.memory_sample != Some((rss_pages, minflt))
            && let Ok(n) = read_held(&mut p.statm, &mut self.path, pid, "statm", &mut self.buf)
            && let Some((resident, shared)) = parse::statm(&self.buf[..n])
        {
            p.memory_sample = Some((resident, minflt));
            p.memory = resident.saturating_sub(shared) * self.page_size;
        }

        if p.io_denied {
            p.io_bytes = None;
            return Some(threads);
        }
        let bytes = match read_held(&mut p.io, &mut self.path, pid, "io", &mut self.buf) {
            Ok(n) => parse::pid_io(&self.buf[..n]),
            Err(e) => {
                p.io_denied = e.kind() == io::ErrorKind::PermissionDenied;
                None
            }
        };
        p.update_io(bytes, dt, born_since_scan);
        Some(threads)
    }

    fn record_history(&mut self) {
        let capacity = samples_in(HISTORY, self.tick);
        self.hist_cpu.push(self.cpu);
        if self.hist_threads.len() < self.thread_load.len() {
            self.hist_threads
                .resize(self.thread_load.len(), Ring::new(capacity));
        }
        for (ring, &load) in self.hist_threads.iter_mut().zip(&self.thread_load) {
            ring.push(load);
        }
        self.hist_mem.push(percent(self.mem.used(), self.mem.total));
        self.hist_swap
            .push(percent(self.mem.swap_used(), self.mem.swap_total));
        self.hist_net_down.push(self.net_down);
        self.hist_net_up.push(self.net_up);
        self.hist_disk_read.push(self.disk_read);
        self.hist_disk_write.push(self.disk_write);
        if self.gpu.is_some() {
            self.hist_gpu.push(self.gpu_now.load);
            let (used, total) = self.gpu_now.memory.unwrap_or_default();
            self.hist_gpu_mem.push(percent(used, total));
        }
    }

    fn ring(&self, name: &str) -> Option<&Ring> {
        match name {
            metric::CPU => Some(&self.hist_cpu),
            metric::MEMORY => Some(&self.hist_mem),
            metric::SWAP => Some(&self.hist_swap),
            metric::NET_DOWN => Some(&self.hist_net_down),
            metric::NET_UP => Some(&self.hist_net_up),
            metric::DISK_READ => Some(&self.hist_disk_read),
            metric::DISK_WRITE => Some(&self.hist_disk_write),
            metric::GPU if self.gpu.is_some() => Some(&self.hist_gpu),
            metric::GPU_MEMORY if self.gpu.is_some() => Some(&self.hist_gpu_mem),
            _ => {
                let index: usize = name.strip_prefix(metric::CPU_THREAD_PREFIX)?.parse().ok()?;
                self.hist_threads.get(index)
            }
        }
    }

    /// Up to `seconds` of a metric, oldest first. `None` for an unknown metric.
    pub fn history(&self, name: &str, seconds: u32) -> Option<Vec<f64>> {
        let n = samples_in(Duration::from_secs(u64::from(seconds)), self.tick);
        Some(self.ring(name)?.last(n).collect())
    }

    /// The last minute of a metric, brought down to at most `points` values (each a bucket's peak).
    pub fn sparkline(&self, name: &str, points: u32) -> Option<Vec<f64>> {
        let n = samples_in(SPARKLINE, self.tick);
        Some(self.ring(name)?.downsample(n, points as usize))
    }

    pub fn thread_load(&self) -> &[f64] {
        &self.thread_load
    }

    /// Latest load of each physical core: the average of its threads.
    pub fn core_load(&self) -> Vec<f64> {
        self.cores
            .iter()
            .map(|threads| {
                let loads: Vec<f64> = threads
                    .iter()
                    .filter_map(|&t| self.thread_load.get(t).copied())
                    .collect();
                loads.iter().sum::<f64>() / loads.len().max(1) as f64
            })
            .collect()
    }

    pub fn summary(&self) -> HashMap<String, OwnedVariant> {
        let mut m = HashMap::with_capacity(40);
        let mut put = |k: &str, v: OwnedVariant| {
            m.insert(k.to_owned(), v);
        };
        put(summary::SEQ, self.seq.into());
        put(summary::TICK_MS, millis(self.tick).into());
        put(summary::CPU, self.cpu.into());
        put(summary::CPU_THREADS, (self.thread_load.len() as u32).into());
        if let Some(v) = self.freq_avg_mhz {
            put(summary::CPU_FREQ_MHZ, v.into());
        }
        if let Some(v) = self.freq_max_mhz {
            put(summary::CPU_FREQ_MAX_MHZ, v.into());
        }
        if let Some(v) = self.temp_c {
            put(summary::CPU_TEMP, v.into());
        }
        if let Some(v) = self.cpu_cores {
            put(summary::CPU_CORES, v.into());
        }
        if let Some(v) = &self.cpu_model {
            put(summary::CPU_MODEL, Str::from(v.clone()).into());
        }
        put(summary::MEM_USED, self.mem.used().into());
        put(summary::MEM_TOTAL, self.mem.total.into());
        put(summary::MEM_FREE, self.mem.free.into());
        put(summary::SWAP_USED, self.mem.swap_used().into());
        put(summary::SWAP_TOTAL, self.mem.swap_total.into());
        if self.net_dev.is_some() {
            put(summary::NET_DOWN, self.net_down.into());
            put(summary::NET_UP, self.net_up.into());
            put(summary::NET_PEAK_DOWN, self.net_peak.0.into());
            put(summary::NET_PEAK_UP, self.net_peak.1.into());
        }
        if self.diskstats.is_some() {
            put(summary::DISK_READ, self.disk_read.into());
            put(summary::DISK_WRITE, self.disk_write.into());
        }
        if let Some([l1, l5, l15]) = self.load {
            put(summary::LOAD_1, l1.into());
            put(summary::LOAD_5, l5.into());
            put(summary::LOAD_15, l15.into());
        }
        let uptime = uptime_secs();
        if uptime < f64::MAX {
            put(summary::UPTIME, (uptime as u64).into());
        }
        if let Some(gpu) = &self.gpu {
            let r = &self.gpu_now;
            put(summary::GPU, r.load.into());
            put(summary::GPU_NAME, Str::from(gpu.name().to_owned()).into());
            put(summary::GPU_SOURCE, Str::from(gpu.source()).into());
            let mut opt = |k: &str, v: Option<f64>| {
                if let Some(v) = v {
                    put(k, v.into());
                }
            };
            opt(summary::GPU_ENCODER, r.encoder);
            opt(summary::GPU_TEMP, r.temp);
            opt(summary::GPU_POWER, r.power);
            opt(summary::GPU_POWER_LIMIT, r.power_limit);
            opt(summary::GPU_CLOCK_MHZ, r.clock);
            opt(summary::GPU_FAN, r.fan);
            if let Some((used, total)) = r.memory {
                put(summary::GPU_MEM_USED, used.into());
                put(summary::GPU_MEM_TOTAL, total.into());
            }
        }
        if self.last_proc_scan.is_some() {
            put(summary::PROCESSES, self.process_count.into());
            put(summary::THREADS, self.thread_count.into());
        }
        put(summary::COLLECTOR_CPU, self.self_cpu.into());
        put(summary::COLLECTOR_RSS, self.self_rss.into());
        put(summary::HISTORY_SECONDS, (HISTORY.as_secs() as u32).into());
        m
    }

    /// Processes as of the last scan. Calling this keeps the scans going; the first call after
    /// a quiet spell scans right away, but has no earlier scan to measure CPU use against, so
    /// it reports 0% CPU until the next tick.
    pub fn processes(
        &mut self,
        sort_by: &str,
        filter: &str,
        limit: u32,
    ) -> Result<Vec<ProcessInfo>, UnknownSort> {
        let now = Instant::now();
        self.process_demand = Some(now);
        if self.last_proc_scan.is_none() {
            self.scan_processes(now);
        }
        // A number also finds the process with that PID.
        let pid: Option<u32> = filter.trim().parse().ok();
        let mut rows: Vec<(&u32, &Proc)> = self
            .procs
            .iter()
            .filter(|(id, p)| {
                filter.is_empty()
                    || pid == Some(**id)
                    || contains_ignore_case(&p.name, filter)
                    || contains_ignore_case(&p.cmdline, filter)
            })
            .collect();
        let desc = |a: f64, b: f64| b.total_cmp(&a);
        match sort_by {
            sort::CPU | "" => rows.sort_by(|a, b| desc(a.1.cpu, b.1.cpu).then(a.0.cmp(b.0))),
            sort::MEMORY => rows.sort_by(|a, b| b.1.memory.cmp(&a.1.memory).then(a.0.cmp(b.0))),
            sort::DISK => rows.sort_by(|a, b| desc(a.1.disk(), b.1.disk()).then(a.0.cmp(b.0))),
            sort::THREADS => rows.sort_by(|a, b| b.1.threads.cmp(&a.1.threads).then(a.0.cmp(b.0))),
            sort::GPU => {
                let gpu = |pid: &u32| self.gpu_procs.get(pid).map_or(-1.0, |u| u.load);
                rows.sort_by(|a, b| desc(gpu(a.0), gpu(b.0)).then(a.0.cmp(b.0)))
            }
            sort::PID => rows.sort_by_key(|r| *r.0),
            sort::NAME => {
                rows.sort_by(|a, b| cmp_ignore_case(&a.1.name, &b.1.name).then(a.0.cmp(b.0)))
            }
            _ => return Err(UnknownSort),
        }
        if limit > 0 {
            rows.truncate(limit as usize);
        }
        Ok(rows
            .into_iter()
            .map(|(&pid, p)| ProcessInfo {
                pid,
                ppid: p.ppid,
                uid: p.uid,
                name: p.name.clone(),
                state: p.state,
                cpu: p.cpu,
                memory: p.memory,
                gpu: self.gpu_procs.get(&pid).map_or(-1.0, |u| u.load),
                disk: p.disk(),
                threads: p.threads,
                app: p.app.clone(),
            })
            .collect())
    }

    /// More about one process, for `ProcessDetail`, except what [`DetailExtras::read`] adds.
    /// Asking starts (or continues) its CPU history and keeps processes scanned. `None` if
    /// there is no such process.
    pub fn process_detail(
        &mut self,
        pid: u32,
    ) -> Option<(HashMap<String, OwnedVariant>, DetailExtras)> {
        let now = Instant::now();
        self.process_demand = Some(now);
        if self.last_proc_scan.is_none() {
            self.scan_processes(now);
        }
        let p = self.procs.get(&pid)?;
        let capacity = samples_in(SPARKLINE, self.tick);
        let watch = self.watched.entry(pid).or_insert_with(|| Watch {
            start_time: p.start_time,
            cpu: Ring::new(capacity),
            asked: now,
        });
        if watch.start_time != p.start_time {
            watch.start_time = p.start_time;
            watch.cpu = Ring::new(capacity);
        }
        watch.asked = now;
        let cpu_history: Vec<f64> = watch.cpu.last(capacity).collect();

        let mut m = HashMap::with_capacity(20);
        let mut put = |k: &str, v: OwnedVariant| {
            m.insert(k.to_owned(), v);
        };
        put(detail::PID, pid.into());
        put(detail::PPID, p.ppid.into());
        if let Some(parent) = self.procs.get(&p.ppid) {
            put(detail::PARENT_NAME, Str::from(parent.name.clone()).into());
        }
        put(detail::UID, p.uid.into());
        put(detail::NAME, Str::from(p.name.clone()).into());
        put(detail::CMDLINE, Str::from(p.cmdline.clone()).into());
        put(detail::APP, Str::from(p.app.clone()).into());
        put(detail::STATE, p.state.into());
        put(detail::NICE, p.nice.into());
        put(detail::THREADS, p.threads.into());
        put(detail::CPU, p.cpu.into());
        put(detail::MEMORY, p.memory.into());
        if let Some(u) = self.gpu_procs.get(&pid) {
            put(detail::GPU, u.load.into());
            if let Some(m) = u.memory {
                put(detail::GPU_MEMORY, m.into());
            }
        }
        if let Some(boot) = self.boot_time {
            let started = boot + (p.start_time as f64 / self.clk_tck) as u64;
            put(detail::START_TIME, started.into());
        }
        if p.io_bytes.is_some() {
            put(detail::READ, p.read.into());
            put(detail::WRITE, p.write.into());
        }
        put(detail::CPU_HISTORY, variant(cpu_history));
        let uid = p.uid;
        let extras = DetailExtras {
            pid,
            start_time: p.start_time,
            own: !p.kernel_thread && p.uid == self.euid,
        };
        let user = self
            .users
            .entry(uid)
            .or_insert_with(|| user_name(uid).unwrap_or_else(|| uid.to_string()));
        put(detail::USER, Str::from(user.clone()).into());
        Some((m, extras))
    }

    /// Whole disks as of the last sample, by name. Disks without media (a card reader's empty
    /// slot) are left out; their size is read now, as it changes when media goes in.
    pub fn disks(&self) -> Vec<DiskInfo> {
        let mut out: Vec<DiskInfo> = self
            .disks
            .iter()
            .filter(|d| d.whole)
            .filter_map(|d| {
                let name = String::from_utf8_lossy(&d.name).into_owned();
                let sectors = std::fs::read(format!("/sys/block/{name}/size")).ok()?;
                let size = parse::single_u64(&sectors)?.saturating_mul(512);
                (size > 0).then(|| DiskInfo {
                    name,
                    model: d.model.clone(),
                    read: d.read,
                    write: d.write,
                    busy: d.busy,
                    size,
                })
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Network interfaces as of the last sample, except loopback, physical ones first. Their
    /// state and addresses are read now.
    pub fn interfaces(&self) -> Vec<InterfaceInfo> {
        let mut addresses = addresses();
        let mut out: Vec<InterfaceInfo> = self
            .net_ifs
            .iter()
            .filter(|n| *n.name != *b"lo")
            .map(|n| {
                let name = String::from_utf8_lossy(&n.name).into_owned();
                let state = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"))
                    .map(|s| s.trim().to_owned())
                    .unwrap_or_else(|_| "unknown".to_owned());
                InterfaceInfo {
                    kind: n.kind.to_owned(),
                    state,
                    down: n.down,
                    up: n.up,
                    rx_total: n.rx,
                    tx_total: n.tx,
                    addresses: addresses
                        .remove(&name)
                        .unwrap_or_default()
                        .iter()
                        .map(IpAddr::to_string)
                        .collect(),
                    name,
                }
            })
            .collect();
        out.sort_by(|a, b| {
            let virt = |i: &InterfaceInfo| i.kind == VIRTUAL;
            virt(a).cmp(&virt(b)).then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    /// The GPU's temperature and power as of the last sample, as sensors.
    pub fn gpu_sensors(&self) -> Vec<SensorInfo> {
        let mut out = Vec::new();
        if let Some(gpu) = &self.gpu {
            let r = &self.gpu_now;
            let readings = [
                ("GPU", hwmon::Kind::Temperature, r.temp, gpu.temp_limit()),
                ("Board", hwmon::Kind::Power, r.power, r.power_limit),
            ];
            for (label, kind, value, high) in readings {
                let Some(value) = value else { continue };
                out.push(SensorInfo {
                    chip: gpu.name().to_owned(),
                    label: label.to_owned(),
                    kind: kind.as_str().to_owned(),
                    id: format!("{}/{}", gpu.source(), kind.as_str()),
                    value,
                    high: high.unwrap_or(-1.0),
                });
            }
        }
        out
    }

    /// For `--dump`: a short description of each sensor that was found.
    pub fn describe(&self) -> String {
        let gpu = match &self.gpu {
            Some(g) => format!("{} via {}", g.name(), g.source()),
            None => "none readable".to_owned(),
        };
        format!(
            "cpu: {} threads, model {:?}, cpufreq files {}, temperature sensor {}\ngpu: {gpu}",
            self.thread_load.len(),
            self.cpu_model.as_deref().unwrap_or("unknown"),
            self.freq.len(),
            if self.temp.is_some() {
                "found"
            } else {
                "not found"
            },
        )
    }
}

impl Proc {
    /// First sight of a process; [`Proc::read_exec`] fills in the rest.
    fn new(start_time: u64, kernel_thread: bool) -> Self {
        Proc {
            start_time,
            seen: 0,
            ppid: 0,
            uid: 0,
            comm: Box::default(),
            name: String::new(),
            cmdline: String::new(),
            kernel_thread,
            app: String::new(),
            // Kernel threads aren't apps; anything else gets its cgroup read on this tick.
            app_settled: kernel_thread,
            state: b'?',
            nice: 0,
            threads: 0,
            cpu_ticks: 0,
            cpu: 0.0,
            memory: 0,
            memory_sample: None,
            stat: None,
            statm: None,
            io: None,
            io_bytes: None,
            io_denied: kernel_thread,
            read: 0.0,
            write: 0.0,
        }
    }

    /// Read what `exec` can change: the owner (a setuid program changes it), the command line,
    /// and from them and `comm` the name. `None` if the process has exited.
    fn read_exec(
        &mut self,
        pid: u32,
        path: &mut String,
        buf: &mut Vec<u8>,
        euid: u32,
    ) -> Option<()> {
        path.clear();
        let _ = write!(path, "/proc/{pid}");
        self.uid = std::fs::metadata(path.as_str()).ok()?.uid();
        self.cmdline = if self.kernel_thread {
            String::new()
        } else {
            set_path(path, pid, "cmdline");
            match read_into(path, buf) {
                Ok(()) => cmdline_string(buf),
                Err(_) => String::new(),
            }
        };
        let comm = String::from_utf8_lossy(&self.comm).into_owned();
        self.name = display_name(comm, &self.cmdline);
        // Midway through an exec the new `comm` is set before the new command line; a zombie
        // has none at all. Forget `comm` so the next scan reads again.
        if self.cmdline.is_empty() && !self.kernel_thread {
            self.comm = Box::default();
        }
        // Only our own processes' I/O counters are readable; don't knock on the others.
        self.io_denied = self.kernel_thread || self.uid != euid;
        Some(())
    }

    fn update_io(
        &mut self,
        bytes: Option<(u64, u64)>,
        dt: Option<Duration>,
        born_since_scan: bool,
    ) {
        let prev = if born_since_scan {
            Some((0, 0))
        } else {
            self.io_bytes
        };
        // A missing read invalidates the baseline. Otherwise the next tick
        // would count several intervals of activity as one.
        self.io_bytes = bytes;
        (self.read, self.write) = match (prev, bytes, dt) {
            (Some((r0, w0)), Some((r1, w1)), Some(dt)) if !dt.is_zero() => {
                let secs = dt.as_secs_f64();
                (
                    r1.saturating_sub(r0) as f64 / secs,
                    w1.saturating_sub(w0) as f64 / secs,
                )
            }
            _ => (0.0, 0.0),
        };
    }

    /// Read + write, bytes per second; negative when unreadable.
    fn disk(&self) -> f64 {
        if self.io_bytes.is_none() {
            -1.0
        } else {
            self.read + self.write
        }
    }
}

/// An array as a variant. Only file descriptors can fail to convert, and arrays of numbers
/// hold none.
fn variant<T>(values: Vec<T>) -> OwnedVariant
where
    T: zbus::zvariant::Type + Into<zbus::Variant<'static>>,
{
    OwnedVariant::try_from(zbus::Variant::from(values)).unwrap_or_else(|_| 0u8.into())
}

/// Seconds since boot, counting time suspended, as `/proc/[pid]/stat` start times do.
fn uptime_secs() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid timespec to write to.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) } != 0 {
        return f64::MAX;
    }
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// The name of the user with this uid, from the password database.
fn user_name(uid: u32) -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: an all-zero passwd is a valid value for getpwuid_r to overwrite.
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result = std::ptr::null_mut();
    // SAFETY: the pointers are valid for the duration of the call and `buf` is as long as we
    // say; on success `result` points at `pwd`, whose strings point into `buf`.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) };
    if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    // SAFETY: getpwuid_r succeeded, so pw_name is a NUL-terminated string inside `buf`.
    let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

fn set_path(path: &mut String, pid: u32, file: &str) {
    path.clear();
    let _ = write!(path, "/proc/{pid}/{file}");
}

/// Read a per-process file through the open handle in `slot`, opening it first if needed.
/// A failed read closes the handle.
fn read_held(
    slot: &mut Option<File>,
    path: &mut String,
    pid: u32,
    file: &str,
    buf: &mut Vec<u8>,
) -> io::Result<usize> {
    if slot.is_none() {
        set_path(path, pid, file);
        *slot = Some(File::open(&*path)?);
    }
    let result = match slot {
        Some(f) => pread_pid(f, buf),
        None => return Err(io::ErrorKind::NotFound.into()),
    };
    if result.is_err() {
        *slot = None;
    }
    result
}

/// Number of ticks in `d`, at least one.
fn samples_in(d: Duration, tick: Duration) -> usize {
    let n = d.as_millis().div_ceil(tick.as_millis().max(1));
    usize::try_from(n).unwrap_or(usize::MAX).max(1)
}

fn millis(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

/// `/proc/[pid]/cmdline` separates arguments with NULs and usually ends in one.
fn cmdline_string(buf: &[u8]) -> String {
    let trimmed = buf.strip_suffix(b"\0").unwrap_or(buf);
    String::from_utf8_lossy(trimmed).replace('\0', " ")
}

/// `comm` is cut to 15 bytes; when it was, recover the full name from the program path.
fn display_name(comm: String, cmdline: &str) -> String {
    if comm.len() < COMM_MAX {
        return comm;
    }
    let argv0 = cmdline.split(' ').next().unwrap_or("");
    let base = argv0.rsplit('/').next().unwrap_or(argv0);
    if base.len() > comm.len() && base.starts_with(&comm) {
        base.to_owned()
    } else {
        comm
    }
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    let (h, n) = (haystack.as_bytes(), needle.as_bytes());
    n.is_empty() || n.len() <= h.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn cmp_ignore_case(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

/// `wireless`, `wired` (backed by a device) or `virtual`.
fn interface_kind(name: &[u8]) -> &'static str {
    let Ok(name) = std::str::from_utf8(name) else {
        return VIRTUAL;
    };
    let dir = Path::new("/sys/class/net").join(name);
    if dir.join("wireless").exists() || dir.join("phy80211").exists() {
        WIRELESS
    } else if name != "lo" && dir.join("device").exists() {
        WIRED
    } else {
        VIRTUAL
    }
}

/// Each interface's addresses, IPv4 first. IPv6 link-local addresses (`fe80::`) are left out:
/// every interface has one, and they are no use away from the link.
fn addresses() -> HashMap<String, Vec<IpAddr>> {
    let mut out: HashMap<String, Vec<IpAddr>> = HashMap::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: on success, getifaddrs points `list` at a list that is freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return out;
    }
    let mut node = list;
    while !node.is_null() {
        // SAFETY: `node` is a node of the list getifaddrs returned, which isn't freed yet.
        let ifa = unsafe { &*node };
        node = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` points at a socket address of the family it names.
        let addr = unsafe {
            match i32::from((*ifa.ifa_addr).sa_family) {
                libc::AF_INET => {
                    let sa = &*ifa.ifa_addr.cast::<libc::sockaddr_in>();
                    IpAddr::V4(Ipv4Addr::from(u32::from_be(sa.sin_addr.s_addr)))
                }
                libc::AF_INET6 => {
                    let sa = &*ifa.ifa_addr.cast::<libc::sockaddr_in6>();
                    IpAddr::V6(Ipv6Addr::from(sa.sin6_addr.s6_addr))
                }
                _ => continue,
            }
        };
        if let IpAddr::V6(v6) = addr
            && v6.is_unicast_link_local()
        {
            continue;
        }
        // SAFETY: `ifa_name` is a NUL-terminated string in the same list.
        let name = unsafe { CStr::from_ptr(ifa.ifa_name) };
        out.entry(name.to_string_lossy().into_owned())
            .or_default()
            .push(addr);
    }
    // SAFETY: `list` came from getifaddrs and is freed once, after its last use.
    unsafe { libc::freeifaddrs(list) };
    for addrs in out.values_mut() {
        addrs.sort_by_key(IpAddr::is_ipv6);
    }
    out
}

/// A whole disk backed by hardware: it has `/sys/block/<name>/device`. That leaves out
/// partitions (not in `/sys/block`) and the virtual devices whose traffic also reaches a disk
/// or none at all: loop, ram, zram, device-mapper, md and nbd. Optical drives (`sr*`) are left
/// out too.
fn whole_disk(name: &str) -> bool {
    !name.starts_with("sr") && Path::new("/sys/block").join(name).join("device").exists()
}

/// On-disk filesystems. Not listed: read-only images (squashfs, erofs: snaps and AppImages,
/// always full), optical media (iso9660, udf), and zfs, whose datasets aren't mounted from a
/// `/dev` path.
const DISK_FILESYSTEMS: &[&[u8]] = &[
    b"ext2",
    b"ext3",
    b"ext4",
    b"xfs",
    b"btrfs",
    b"bcachefs",
    b"f2fs",
    b"jfs",
    b"reiserfs",
    b"nilfs2",
    b"vfat",
    b"msdos",
    b"exfat",
    b"ntfs",
    b"ntfs3",
    b"fuseblk",
    b"hfs",
    b"hfsplus",
];

/// Mounted on-disk filesystems, one entry per filesystem, read now. A filesystem whose size
/// can't be read is left out.
pub fn filesystems() -> Vec<FilesystemInfo> {
    let Ok(buf) = std::fs::read("/proc/self/mountinfo") else {
        return Vec::new();
    };
    let mut out: Vec<FilesystemInfo> = disk_mounts(&buf)
        .into_iter()
        .filter_map(|g| {
            let (used, total, available) = g.mounts.iter().find_map(|m| statvfs(m))?;
            Some(FilesystemInfo {
                device: device_name(g.source),
                fstype: String::from_utf8_lossy(g.fstype).into_owned(),
                mounts: g
                    .mounts
                    .iter()
                    .map(|m| String::from_utf8_lossy(m).into_owned())
                    .collect(),
                used,
                total,
                available,
            })
        })
        .collect();
    out.sort_by(|a, b| a.mounts.cmp(&b.mounts));
    out
}

/// Every mount of one filesystem.
struct MountGroup<'a> {
    dev: &'a [u8],
    source: &'a [u8],
    fstype: &'a [u8],
    /// Unescaped, shortest first.
    mounts: Vec<Vec<u8>>,
}

/// Mounts of on-disk filesystems from `/dev`, grouped by filesystem.
fn disk_mounts(buf: &[u8]) -> Vec<MountGroup<'_>> {
    let mut groups: Vec<MountGroup> = Vec::new();
    for m in parse::mountinfo(buf) {
        if !m.source.starts_with(b"/dev/") || !DISK_FILESYSTEMS.contains(&m.fstype) {
            continue;
        }
        let point = parse::unescape_mount(m.mount_point);
        match groups.iter_mut().find(|g| g.dev == m.dev) {
            Some(g) => g.mounts.push(point),
            None => groups.push(MountGroup {
                dev: m.dev,
                source: m.source,
                fstype: m.fstype,
                mounts: vec![point],
            }),
        }
    }
    for g in &mut groups {
        g.mounts
            .sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        g.mounts.dedup();
    }
    groups
}

/// The kernel's name for a device path: `/dev/mapper/luks-…` is `dm-0`.
fn device_name(source: &[u8]) -> String {
    let path = Path::new(OsStr::from_bytes(source));
    let resolved = std::fs::canonicalize(path).ok();
    let name = resolved.as_deref().unwrap_or(path).file_name();
    name.map_or_else(
        || String::from_utf8_lossy(source).into_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Bytes used, in all, and available to an ordinary user, counted as `df` does.
fn statvfs(path: &[u8]) -> Option<(u64, u64, u64)> {
    let path = CString::new(path).ok()?;
    // SAFETY: an all-zero statvfs is a valid value for statvfs to overwrite.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is NUL-terminated and `st` is valid to write to.
    if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize;
    Some((
        st.f_blocks.saturating_sub(st.f_bfree).saturating_mul(block),
        st.f_blocks.saturating_mul(block),
        st.f_bavail.saturating_mul(block),
    ))
}

/// One `scaling_cur_freq` file per hardware thread that has cpufreq.
fn open_cpufreq() -> Vec<SysFile> {
    let Ok(dir) = std::fs::read_dir("/sys/devices/system/cpu") else {
        return Vec::new();
    };
    let mut files: Vec<(u32, SysFile)> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let index: u32 = name.to_str()?.strip_prefix("cpu")?.parse().ok()?;
            let file = SysFile::open(e.path().join("cpufreq/scaling_cur_freq")).ok()?;
            Some((index, file))
        })
        .collect();
    files.sort_by_key(|(i, _)| *i);
    files.into_iter().map(|(_, f)| f).collect()
}

/// The CPU package temperature input, found by driver name rather than hwmon index, which
/// changes between boots.
fn open_cpu_temp() -> Option<SysFile> {
    // Driver name, then the labels to look for in order of preference.
    const SENSORS: &[(&str, &[&str])] = &[
        ("k10temp", &["Tdie", "Tctl"]),
        ("zenpower", &["Tdie", "Tctl"]),
        ("coretemp", &["Package id 0"]),
    ];
    let mut found: Option<(usize, std::path::PathBuf)> = None;
    for hwmon in std::fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let dir = hwmon.path();
        let Ok(name) = std::fs::read_to_string(dir.join("name")) else {
            continue;
        };
        let Some((_, labels)) = SENSORS.iter().find(|(n, _)| *n == name.trim()) else {
            continue;
        };
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let file = entry.file_name();
            let Some(stem) = file.to_str().and_then(|f| f.strip_suffix("_label")) else {
                continue;
            };
            let Ok(label) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let Some(rank) = labels.iter().position(|l| *l == label.trim()) else {
                continue;
            };
            if found.as_ref().is_none_or(|(best, _)| rank < *best) {
                found = Some((rank, dir.join(format!("{stem}_input"))));
            }
        }
    }
    SysFile::open(found?.1).ok()
}

/// Which of `threads` hardware threads share a physical core, from each one's
/// `core_cpus_list` (`thread_siblings_list` on kernels before 5.7). On x86 a core's two
/// threads are usually numbered N and N + cores, not side by side. A thread whose list can't
/// be read counts as a core of its own.
fn core_groups(threads: usize) -> Vec<Vec<usize>> {
    let siblings = |t: usize| {
        let dir = format!("/sys/devices/system/cpu/cpu{t}/topology");
        ["core_cpus_list", "thread_siblings_list"]
            .iter()
            .find_map(|f| std::fs::read(format!("{dir}/{f}")).ok())
            .and_then(|buf| parse::cpu_list(&buf))
    };
    group_cores(threads, siblings)
}

fn group_cores(threads: usize, siblings: impl Fn(usize) -> Option<Vec<usize>>) -> Vec<Vec<usize>> {
    // Each thread joins the core named by the lowest thread it shares a core with.
    let mut group_of = vec![usize::MAX; threads];
    let mut cores: Vec<Vec<usize>> = Vec::new();
    for t in 0..threads {
        let first = siblings(t)
            .and_then(|s| s.into_iter().filter(|&s| s < threads).min())
            .filter(|&f| f <= t)
            .unwrap_or(t);
        if group_of[first] == usize::MAX {
            group_of[first] = cores.len();
            cores.push(Vec::new());
        }
        group_of[t] = group_of[first];
        cores[group_of[t]].push(t);
    }
    cores
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_threads_by_core() {
        // Two cores of two threads, numbered N and N + 2, then an E-core of its own.
        let siblings = |t| match t {
            0 | 2 => Some(vec![0, 2]),
            1 | 3 => Some(vec![1, 3]),
            4 => Some(vec![4]),
            _ => None,
        };
        assert_eq!(
            group_cores(5, siblings),
            vec![vec![0, 2], vec![1, 3], vec![4]]
        );
        // Unreadable, or naming threads that aren't there: each thread on its own.
        assert_eq!(group_cores(2, |_| None), vec![vec![0], vec![1]]);
        assert_eq!(group_cores(2, |_| Some(vec![7])), vec![vec![0], vec![1]]);
    }

    #[test]
    fn names() {
        assert_eq!(display_name("bash".into(), "/usr/bin/bash"), "bash");
        assert_eq!(
            display_name(
                "gnome-shell-cal".into(),
                "/usr/libexec/gnome-shell-calendar-server"
            ),
            "gnome-shell-calendar-server"
        );
        // A 15-byte name that wasn't cut stays as it is.
        assert_eq!(
            display_name(
                "Isolated Web Co".into(),
                "/usr/lib64/firefox/firefox -contentproc"
            ),
            "Isolated Web Co"
        );
        assert_eq!(
            display_name("kworker/0:0-eve".into(), ""),
            "kworker/0:0-eve"
        );
    }

    #[test]
    fn cmdline() {
        assert_eq!(cmdline_string(b"/bin/sleep\x0010\x00"), "/bin/sleep 10");
        assert_eq!(cmdline_string(b""), "");
    }

    #[test]
    fn matching() {
        assert!(contains_ignore_case("FireFox", "fox"));
        assert!(contains_ignore_case("anything", ""));
        assert!(!contains_ignore_case("fox", "firefox"));
    }

    #[test]
    fn sample_counts() {
        assert_eq!(samples_in(HISTORY, Duration::from_secs(1)), 3600);
        assert_eq!(samples_in(SPARKLINE, Duration::from_millis(250)), 240);
        assert_eq!(samples_in(SPARKLINE, Duration::from_secs(5)), 12);
        assert_eq!(samples_in(Duration::ZERO, Duration::from_secs(1)), 1);
    }

    #[test]
    fn groups_mounts_by_filesystem() {
        // Source, type and mount points of each group.
        let rows = |buf| -> Vec<String> {
            disk_mounts(buf)
                .iter()
                .map(|g| {
                    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                    let mounts: Vec<String> = g.mounts.iter().map(|m| text(m)).collect();
                    format!("{} {} {}", text(g.source), text(g.fstype), mounts.join(","))
                })
                .collect()
        };
        assert_eq!(
            rows(include_bytes!("../tests/fixtures/mountinfo")),
            [
                "/dev/nvme0n1p3 btrfs /,/home",
                "/dev/nvme0n1p2 ext4 /boot",
                "/dev/sda1 btrfs /mnt/pny",
                "/dev/nvme0n1p1 vfat /boot/efi",
            ]
        );
        // Snap images and filesystems not on a block device stay out; the same filesystem
        // mounted twice is one entry.
        let more = b"1 0 7:3 / /snap/core/1 ro - squashfs /dev/loop3 ro\n\
            2 0 0:40 / /mnt/nas rw - nfs4 server:/export rw\n\
            3 0 8:17 / /media/My\\040Disk rw - exfat /dev/sdb1 rw\n\
            4 0 8:17 / /run/x rw - exfat /dev/sdb1 rw\n";
        assert_eq!(rows(more), ["/dev/sdb1 exfat /run/x,/media/My Disk"]);
    }

    #[test]
    fn device_names() {
        assert_eq!(device_name(b"/dev/nowhere/sdz9"), "sdz9");
    }

    /// Runs against the live `/proc` and `/sys` of whatever machine runs the tests.
    #[test]
    fn reads_disks_interfaces_and_sensors() {
        let mut c = Collector::new(MIN_TICK);
        c.sample();
        std::thread::sleep(MIN_TICK);
        c.sample();
        let s = c.summary();
        for key in [
            summary::MEM_FREE,
            summary::DISK_READ,
            summary::LOAD_1,
            summary::LOAD_15,
            summary::UPTIME,
        ] {
            assert!(s.contains_key(key), "missing {key}");
        }
        assert_eq!(c.history(metric::DISK_WRITE, 60).unwrap().len(), 1);
        let disks = c.disks();
        assert!(disks.windows(2).all(|w| w[0].name < w[1].name));
        for d in &disks {
            assert!(d.size > 0 && (0.0..=100.0).contains(&d.busy), "{d:?}");
            assert!(!d.name.starts_with("loop") && !d.name.starts_with("zram"));
        }
        let ifs = c.interfaces();
        assert!(ifs.iter().all(|i| i.name != "lo"));
        let physical = |i: &InterfaceInfo| i.kind != VIRTUAL;
        assert!(ifs.windows(2).all(|w| physical(&w[0]) >= physical(&w[1])));
        for i in &ifs {
            let v6 = i.addresses.iter().position(|a| a.contains(':'));
            let v4 = i.addresses.iter().rposition(|a| a.contains('.'));
            assert!(v4.zip(v6).is_none_or(|(v4, v6)| v4 < v6), "{i:?}");
        }
        let mut sensors = hwmon::Sensors::new(hwmon::HWMON).read(Instant::now());
        sensors.extend(c.gpu_sensors());
        for s in &sensors {
            assert!(!s.chip.is_empty() && !s.label.is_empty() && !s.id.is_empty());
        }
        let fs = filesystems();
        for f in &fs {
            assert!(f.used <= f.total && !f.mounts.is_empty(), "{f:?}");
        }
    }

    /// Runs against the live `/proc` of whatever machine runs the tests.
    #[test]
    fn net_peak_starts_low_and_only_rises() {
        let mut c = Collector::new(MIN_TICK);
        assert_eq!(c.net_peak(), (NET_PEAK_FLOOR, NET_PEAK_FLOOR));
        c.set_net_peak((52e6, f64::NAN));
        assert_eq!(c.net_peak(), (52e6, NET_PEAK_FLOOR));
        c.set_net_peak((0.0, 0.0));
        assert_eq!(c.net_peak(), (52e6, NET_PEAK_FLOOR));
        c.sample();
        assert!(c.summary().contains_key(summary::NET_PEAK_DOWN));
    }

    #[test]
    fn counts_cpu_for_jobs_born_during_the_sample() {
        let mut c = Collector::new(MIN_TICK);
        c.clk_tck = 100.0;
        c.thread_load = vec![0.0; 4];
        let mut sample = |dt, uptime| {
            // Simulate PID reuse. The new job started at 24.71 s and used two ticks.
            let pid = std::process::id();
            let mut old = Proc::new(1, true);
            old.stat = Some(File::open("tests/fixtures/pid_stat_spaces").unwrap());
            c.procs.insert(pid, old);
            c.sample_process(pid, dt, uptime).unwrap();
            c.procs[&pid].cpu
        };
        assert_eq!(sample(None, 25.0), 0.0);
        assert_eq!(sample(Some(Duration::from_secs(1)), 25.0), 0.5);
        assert_eq!(sample(Some(Duration::from_secs(1)), 26.0), 0.0);
    }

    #[test]
    fn disk_usage_counts_new_jobs_and_resets_after_a_missing_read() {
        let mut p = Proc::new(0, false);
        let dt = Some(Duration::from_secs(2));
        p.update_io(Some((100, 200)), dt, true);
        assert_eq!(p.disk(), 150.0);
        p.update_io(None, dt, false);
        assert_eq!(p.disk(), -1.0);
        p.update_io(Some((400, 500)), dt, false);
        assert_eq!(p.disk(), 0.0);
        p.update_io(Some((410, 530)), dt, false);
        assert_eq!(p.disk(), 20.0);
    }

    #[test]
    fn private_memory_refreshes_after_faults_at_fixed_rss() {
        let stat = parse::pid_stat(include_bytes!("../tests/fixtures/pid_stat")).unwrap();
        let mut c = Collector::new(MIN_TICK);
        let mut p = Proc::new(stat.start_time, false);
        p.comm = stat.comm.into();
        p.app_settled = true;
        p.io_denied = true;
        // Both handles point to fixtures. Simulate an earlier reading with the same RSS
        // as stat, fewer faults and just 48 private pages.
        p.stat = Some(File::open("tests/fixtures/pid_stat").unwrap());
        p.statm = Some(File::open("tests/fixtures/pid_statm").unwrap());
        p.memory_sample = Some((stat.rss_pages, stat.minflt - 1));
        p.memory = 48 * c.page_size;
        c.procs.insert(1, p);
        assert_eq!(c.sample_process(1, None, 0.0), Some(stat.threads));
        assert_eq!(c.procs[&1].memory, (90_577 - 36_356) * c.page_size);
    }

    #[test]
    fn follows_exec() {
        use std::process::{Child, Command, Stdio};
        /// Kills and reaps the child however the test ends.
        struct Reap(Child);
        impl Drop for Reap {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        // The shell waits on its stdin, so the first scan surely sees it before the exec.
        let mut child = Reap(
            Command::new("sh")
                .args(["-c", "read x; exec sleep 5"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        let mut c = Collector::new(MIN_TICK);
        c.scan_processes(Instant::now());
        let p = &c.procs[&pid];
        assert_eq!(
            (p.name.as_str(), p.cmdline.as_str()),
            ("sh", "sh -c read x; exec sleep 5")
        );
        let start_time = p.start_time;

        drop(child.0.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            std::thread::sleep(Duration::from_millis(20));
            c.scan_processes(Instant::now());
            let p = &c.procs[&pid];
            // A scan midway through the exec may see the new name with no command line yet.
            if p.cmdline == "sleep 5" {
                assert_eq!(p.name, "sleep");
                // Still the same process, not a new one under a reused PID.
                assert_eq!(p.start_time, start_time);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "still {:?} / {:?} after the exec",
                p.name,
                p.cmdline
            );
        }
    }

    #[test]
    fn samples_this_machine() {
        let mut c = Collector::new(MIN_TICK);
        c.sample();
        assert!(!c.summary().contains_key(summary::PROCESSES));
        // Asking for processes starts the scans.
        assert!(!c.processes(sort::CPU, "", 0).unwrap().is_empty());
        std::thread::sleep(MIN_TICK);
        c.sample();
        assert_eq!(c.seq(), 2);
        assert!(c.summary().contains_key(summary::PROCESSES));
        assert!(!c.thread_load().is_empty());
        let me = std::process::id();
        let rows = c.processes(sort::PID, "", 0).unwrap();
        let row = rows.iter().find(|r| r.pid == me).unwrap();
        assert!(row.memory > 0);
        assert!(row.disk >= 0.0, "own process io should be readable");
        assert_eq!(c.history(metric::CPU, 60).unwrap().len(), 1);
        assert!(c.history("cpu0", 60).is_some());
        assert!(c.history("nope", 60).is_none());
        assert!(c.processes("nope", "", 0).is_err());
        assert!(c.processes(sort::CPU, "", 3).unwrap().len() <= 3);
        let by_pid = c.processes(sort::CPU, &me.to_string(), 0).unwrap();
        assert!(by_pid.iter().any(|r| r.pid == me));
        let s = c.summary();
        assert!(s.contains_key(summary::MEM_TOTAL));
        // With a readable GPU, its keys and history are there; without one, neither is.
        let has_gpu = c.gpu.is_some();
        assert_eq!(s.contains_key(summary::GPU), has_gpu);
        assert_eq!(s.contains_key(summary::GPU_NAME), has_gpu);
        assert_eq!(c.history(metric::GPU, 60).is_some(), has_gpu);
        assert!(c.processes(sort::GPU, "", 5).is_ok());

        // Detail of our own process: everything readable, and a history that grows per scan.
        let (mut d, extras) = c.process_detail(me).unwrap();
        let mut cache = PssCache::default();
        extras.read(&mut cache, Instant::now(), &mut d);
        for key in [
            detail::NAME,
            detail::CMDLINE,
            detail::USER,
            detail::PSS,
            detail::READ,
            detail::WRITE,
            detail::START_TIME,
            detail::TIDS,
        ] {
            assert!(d.contains_key(key), "missing {key}");
        }
        let tids = Vec::<u32>::try_from(d[detail::TIDS].try_clone().unwrap()).unwrap();
        assert!(tids.contains(&me));
        let history = |c: &mut Collector| {
            let (d, _) = c.process_detail(me).unwrap();
            Vec::<f64>::try_from(d[detail::CPU_HISTORY].try_clone().unwrap())
                .unwrap()
                .len()
        };
        assert_eq!(history(&mut c), 0);
        std::thread::sleep(MIN_TICK);
        c.sample();
        assert_eq!(history(&mut c), 1);
        // PID 1 belongs to root: no I/O or PSS, but the rest is there.
        if let Some((mut d, extras)) = c.process_detail(1) {
            extras.read(&mut cache, Instant::now(), &mut d);
            assert!(!d.contains_key(detail::READ) && !d.contains_key(detail::PSS));
            assert!(d.contains_key(detail::USER));
        }
        assert!(c.process_detail(u32::MAX).is_none());
    }
}
