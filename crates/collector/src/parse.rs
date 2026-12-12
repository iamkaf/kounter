//! Parsers for `/proc` and `/sys` files. Each takes the file's bytes, allocates nothing, and
//! returns `None` for input it can't make sense of rather than panicking.

/// Split on spaces, skipping empty fields.
fn fields(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|&b| b == b' ').filter(|f| !f.is_empty())
}

/// A whole field of ASCII digits.
pub fn parse_u64(field: &[u8]) -> Option<u64> {
    if field.is_empty() {
        return None;
    }
    let mut n: u64 = 0;
    for &b in field {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(n)
}

fn parse_i64(field: &[u8]) -> Option<i64> {
    match field.split_first() {
        Some((b'-', rest)) => parse_u64(rest)
            .and_then(|n| i64::try_from(n).ok())
            .map(|n| -n),
        _ => parse_u64(field).and_then(|n| i64::try_from(n).ok()),
    }
}

/// A sysfs file holding one number, such as `scaling_cur_freq` or `temp1_input`.
pub fn single_u64(buf: &[u8]) -> Option<u64> {
    parse_u64(buf.trim_ascii())
}

/// A sysfs file holding one number that may be negative, such as `temp1_input`.
pub fn single_i64(buf: &[u8]) -> Option<i64> {
    parse_i64(buf.trim_ascii())
}

/// Jiffies from one `cpu` line of `/proc/stat`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuTimes {
    /// Guest time is already counted in `user` and `nice`, so it is left out.
    pub fn total(&self) -> u64 {
        self.user
            + self.nice
            + self.system
            + self.idle
            + self.iowait
            + self.irq
            + self.softirq
            + self.steal
    }

    pub fn idle_all(&self) -> u64 {
        self.idle + self.iowait
    }

    /// Busy share between `prev` and `self`, 0–100.
    pub fn load_since(&self, prev: &CpuTimes) -> f64 {
        let total = self.total().saturating_sub(prev.total());
        if total == 0 {
            return 0.0;
        }
        let idle = self.idle_all().saturating_sub(prev.idle_all());
        (total.saturating_sub(idle)) as f64 * 100.0 / total as f64
    }
}

fn parse_cpu_times(mut it: impl Iterator<Item = u64>) -> CpuTimes {
    let mut next = || it.next().unwrap_or(0);
    CpuTimes {
        user: next(),
        nice: next(),
        system: next(),
        idle: next(),
        iowait: next(),
        irq: next(),
        softirq: next(),
        steal: next(),
    }
}

/// `/proc/stat`: the aggregate `cpu` line into `total`, and each `cpuN` line into
/// `per_thread[N]`. `per_thread` only grows, so after the first call this doesn't allocate.
/// Threads that are offline keep their previous values.
pub fn proc_stat(buf: &[u8], total: &mut CpuTimes, per_thread: &mut Vec<CpuTimes>) -> Option<()> {
    let mut saw_total = false;
    for line in buf.split(|&b| b == b'\n') {
        let Some(rest) = line.strip_prefix(b"cpu") else {
            // The cpu lines come first; nothing after them is needed.
            break;
        };
        let mut it = fields(rest);
        let first = it.next()?;
        let values = it.filter_map(parse_u64);
        if rest.first() == Some(&b' ') {
            // `first` was the first number of the aggregate line.
            let user = parse_u64(first)?;
            *total = parse_cpu_times(std::iter::once(user).chain(values));
            saw_total = true;
        } else {
            let index = usize::try_from(parse_u64(first)?).ok()?;
            if index >= per_thread.len() {
                per_thread.resize(index + 1, CpuTimes::default());
            }
            per_thread[index] = parse_cpu_times(values);
        }
    }
    saw_total.then_some(())
}

/// The parts of `/proc/meminfo` Kounter uses, in bytes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MemInfo {
    pub total: u64,
    pub free: u64,
    pub available: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

pub fn meminfo(buf: &[u8]) -> Option<MemInfo> {
    let mut m = MemInfo::default();
    let mut found = 0;
    for line in buf.split(|&b| b == b'\n') {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let slot = match &line[..colon] {
            b"MemTotal" => &mut m.total,
            b"MemFree" => &mut m.free,
            b"MemAvailable" => &mut m.available,
            b"SwapTotal" => &mut m.swap_total,
            b"SwapFree" => &mut m.swap_free,
            _ => continue,
        };
        *slot = parse_u64(fields(&line[colon + 1..]).next()?)? * 1024;
        found += 1;
        if found == 5 {
            return Some(m);
        }
    }
    None
}

/// The fields Kounter uses from `/proc/[pid]/stat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PidStat<'a> {
    pub comm: &'a [u8],
    pub state: u8,
    pub ppid: u32,
    /// `PF_*` flags; see [`PF_KTHREAD`].
    pub flags: u32,
    /// Minor page faults, including copy-on-write faults (field 10).
    pub minflt: u64,
    /// User + system time, jiffies.
    pub cpu_ticks: u64,
    pub nice: i32,
    pub threads: u32,
    /// Jiffies after boot. Together with the PID, identifies a process across PID reuse.
    pub start_time: u64,
    /// Resident set size, pages.
    pub rss_pages: u64,
}

/// Set in [`PidStat::flags`] for kernel threads.
pub const PF_KTHREAD: u32 = 0x0020_0000;

/// `/proc/[pid]/stat`. The name sits in parentheses and may itself contain spaces and
/// parentheses, so it runs from the first `(` to the last `)`.
pub fn pid_stat(buf: &[u8]) -> Option<PidStat<'_>> {
    let open = buf.iter().position(|&b| b == b'(')?;
    let close = buf.iter().rposition(|&b| b == b')')?;
    let comm = buf.get(open + 1..close)?;
    // Fields after the name, counted from 0: state ppid pgrp session tty_nr tpgid flags minflt
    // cminflt majflt cmajflt utime(11) stime(12) cutime cstime priority nice(16)
    // num_threads(17) itrealvalue starttime(19) …
    let mut it = fields(buf.get(close + 1..)?.trim_ascii_end());
    let state = *it.next()?.first()?;
    let ppid = u32::try_from(parse_u64(it.next()?)?).ok()?;
    let mut it = it.skip(4);
    let flags = u32::try_from(parse_u64(it.next()?)?).ok()?;
    let minflt = parse_u64(it.next()?)?;
    let mut it = it.skip(3);
    let utime = parse_u64(it.next()?)?;
    let stime = parse_u64(it.next()?)?;
    let mut it = it.skip(3);
    let nice = i32::try_from(parse_i64(it.next()?)?).ok()?;
    let threads = u32::try_from(parse_u64(it.next()?)?).ok()?;
    let start_time = parse_u64(it.nth(1)?)?;
    let rss_pages = parse_u64(it.nth(1)?)?;
    Some(PidStat {
        comm,
        state,
        ppid,
        flags,
        minflt,
        cpu_ticks: utime + stime,
        nice,
        threads,
        start_time,
        rss_pages,
    })
}

/// `/proc/[pid]/statm`: (resident, shared) in pages.
pub fn statm(buf: &[u8]) -> Option<(u64, u64)> {
    let mut it = fields(buf.trim_ascii_end());
    let resident = parse_u64(it.nth(1)?)?;
    let shared = parse_u64(it.next()?)?;
    Some((resident, shared))
}

/// `/proc/[pid]/io`: (read_bytes, write_bytes), the bytes that reached storage.
pub fn pid_io(buf: &[u8]) -> Option<(u64, u64)> {
    let mut read = None;
    let mut write = None;
    for line in buf.split(|&b| b == b'\n') {
        if let Some(v) = line.strip_prefix(b"read_bytes: ") {
            read = parse_u64(v);
        } else if let Some(v) = line.strip_prefix(b"write_bytes: ") {
            write = parse_u64(v);
            break;
        }
    }
    Some((read?, write?))
}

/// `btime` in `/proc/stat`: when the system booted, seconds since the epoch.
pub fn boot_time(buf: &[u8]) -> Option<u64> {
    buf.split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"btime "))
        .and_then(parse_u64)
}

/// `Pss:` in `/proc/[pid]/smaps_rollup`, in bytes.
pub fn smaps_pss(buf: &[u8]) -> Option<u64> {
    let line = buf
        .split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"Pss:"))?;
    let kb = fields(line).next().and_then(parse_u64)?;
    Some(kb * 1024)
}

/// The desktop application a process was launched as, from `/proc/[pid]/cgroup`.
///
/// Desktops start applications in systemd units named
/// `app[-<launcher>]-<id>[@<random>].service` or `app[-<launcher>]-<id>-<random>.scope`, with
/// any `-` inside the id escaped as `\x2d`. Returns the id (`org.kde.konsole`), or `None` for
/// processes outside such a unit.
pub fn cgroup_app(buf: &[u8]) -> Option<String> {
    // The unified hierarchy's line is `0::<path>`.
    let path = buf
        .split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"0::"))?;
    let unit = path
        .rsplit(|&b| b == b'/')
        .find(|c| c.starts_with(b"app-") && (c.ends_with(b".scope") || c.ends_with(b".service")))?;
    let id = if let Some(service) = unit.strip_suffix(b".service") {
        let service = service.split(|&b| b == b'@').next()?;
        service.rsplit(|&b| b == b'-').next()?
    } else {
        // Drop the random part, then take what is left after the launcher, if any.
        let scope = unit.strip_suffix(b".scope")?;
        let mut parts = scope.rsplit(|&b| b == b'-');
        parts.next()?;
        parts.next()?
    };
    if id.is_empty() || id == b"app" {
        return None;
    }
    Some(unescape_unit(id))
}

/// Undo systemd's `\xNN` escapes in a unit name.
fn unescape_unit(s: &[u8]) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\'
            && s.get(i + 1) == Some(&b'x')
            && let Some(byte) = s
                .get(i + 2..i + 4)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 4;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The first `model name` in `/proc/cpuinfo`.
pub fn cpu_model(buf: &[u8]) -> Option<&str> {
    buf.split(|&b| b == b'\n')
        .find_map(|line| line.strip_prefix(b"model name"))
        .and_then(|rest| {
            let colon = rest.iter().position(|&b| b == b':')?;
            std::str::from_utf8(rest[colon + 1..].trim_ascii()).ok()
        })
}

/// Physical cores in `/proc/cpuinfo`: distinct (`physical id`, `core id`) pairs. `None` when
/// the file lists neither (some virtual machines and non-x86 kernels).
pub fn cpu_cores(buf: &[u8]) -> Option<u32> {
    let value = |line: &[u8]| {
        let colon = line.iter().position(|&b| b == b':')?;
        parse_u64(line[colon + 1..].trim_ascii())
    };
    let mut package = 0;
    let mut cores: Vec<(u64, u64)> = Vec::new();
    for line in buf.split(|&b| b == b'\n') {
        if line.starts_with(b"physical id") {
            package = value(line)?;
        } else if line.starts_with(b"core id") {
            let core = (package, value(line)?);
            if !cores.contains(&core) {
                cores.push(core);
            }
        }
    }
    u32::try_from(cores.len()).ok().filter(|&n| n > 0)
}

/// Each interface in `/proc/net/dev` with its received and transmitted byte counters.
pub fn net_dev(buf: &[u8]) -> impl Iterator<Item = (&[u8], u64, u64)> {
    // Two header lines, then `  name: rx_bytes rx_packets … (8 receive fields) tx_bytes …`.
    buf.split(|&b| b == b'\n').skip(2).filter_map(|line| {
        let colon = line.iter().position(|&b| b == b':')?;
        let name = line[..colon].trim_ascii();
        let mut f = fields(&line[colon + 1..]);
        let rx = parse_u64(f.next()?)?;
        let tx = parse_u64(f.nth(7)?)?;
        Some((name, rx, tx))
    })
}

/// A list of CPU numbers as `/sys` writes them: `0,12`, `0-3`, `0-3,8-11`.
pub fn cpu_list(buf: &[u8]) -> Option<Vec<usize>> {
    let mut cpus = Vec::new();
    for part in std::str::from_utf8(buf).ok()?.trim().split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (usize, usize) = (a.parse().ok()?, b.parse().ok()?);
                if b < a || b - a > 4096 {
                    return None;
                }
                cpus.extend(a..=b);
            }
            None => cpus.push(part.parse().ok()?),
        }
    }
    Some(cpus)
}

/// The 1-, 5- and 15-minute load averages in `/proc/loadavg`.
pub fn loadavg(buf: &[u8]) -> Option<[f64; 3]> {
    let mut it = fields(buf.trim_ascii_end());
    let mut next = || -> Option<f64> { std::str::from_utf8(it.next()?).ok()?.parse().ok() };
    Some([next()?, next()?, next()?])
}

/// One device's counters in `/proc/diskstats`. Sectors are 512 bytes whatever the hardware's
/// sector size.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DiskStats {
    pub sectors_read: u64,
    pub sectors_written: u64,
    /// Milliseconds the device had requests in flight.
    pub io_ticks: u64,
}

/// Each device in `/proc/diskstats`, partitions and virtual devices included.
pub fn diskstats(buf: &[u8]) -> impl Iterator<Item = (&[u8], DiskStats)> {
    // `major minor name reads merged sectors ms writes merged sectors ms in_flight io_ticks …`
    buf.split(|&b| b == b'\n').filter_map(|line| {
        let mut f = fields(line).skip(2);
        let name = f.next()?;
        let sectors_read = parse_u64(f.nth(2)?)?;
        let sectors_written = parse_u64(f.nth(3)?)?;
        let io_ticks = parse_u64(f.nth(2)?)?;
        Some((
            name,
            DiskStats {
                sectors_read,
                sectors_written,
                io_ticks,
            },
        ))
    })
}

/// The fields Kounter uses from one line of `/proc/[pid]/mountinfo`. Paths are as the kernel
/// writes them, with space, tab, newline and backslash escaped as octal (`\040`); see
/// [`unescape_mount`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mount<'a> {
    /// `major:minor` of the filesystem: the same for every mount of one filesystem (btrfs
    /// subvolumes included), even when it isn't the block device's own number.
    pub dev: &'a [u8],
    pub mount_point: &'a [u8],
    pub fstype: &'a [u8],
    pub source: &'a [u8],
}

/// Each mount in `/proc/[pid]/mountinfo`: `id parent major:minor root mount_point options
/// [optional fields…] - fstype source super_options`.
pub fn mountinfo(buf: &[u8]) -> impl Iterator<Item = Mount<'_>> {
    buf.split(|&b| b == b'\n').filter_map(|line| {
        let mut f = fields(line).skip(2);
        let dev = f.next()?;
        let mount_point = f.nth(1)?;
        let mut f = f.skip_while(|&field| field != b"-").skip(1);
        Some(Mount {
            dev,
            mount_point,
            fstype: f.next()?,
            source: f.next()?,
        })
    })
}

/// Undo the octal escapes (`\040`) of a path in `mountinfo`.
pub fn unescape_mount(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let octal = s
            .get(i + 1..i + 4)
            .filter(|d| s[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)))
            .and_then(|d| {
                u8::try_from(d.iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0'))).ok()
            });
        match octal {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(s[i]);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROC_STAT: &[u8] = include_bytes!("../tests/fixtures/proc_stat");
    const MEMINFO: &[u8] = include_bytes!("../tests/fixtures/meminfo");
    const PID_STAT: &[u8] = include_bytes!("../tests/fixtures/pid_stat");
    const PID_STAT_SPACES: &[u8] = include_bytes!("../tests/fixtures/pid_stat_spaces");
    const PID_STAT_PARENS: &[u8] = include_bytes!("../tests/fixtures/pid_stat_parens");
    const PID_STAT_KTHREAD: &[u8] = include_bytes!("../tests/fixtures/pid_stat_kthread");
    const PID_STATM: &[u8] = include_bytes!("../tests/fixtures/pid_statm");
    const PID_IO: &[u8] = include_bytes!("../tests/fixtures/pid_io");
    const NET_DEV: &[u8] = include_bytes!("../tests/fixtures/net_dev");
    const CORE_CPUS_LIST: &[u8] = include_bytes!("../tests/fixtures/core_cpus_list");

    #[test]
    fn cpu_lists() {
        assert_eq!(cpu_list(CORE_CPUS_LIST), Some(vec![0, 12]));
        assert_eq!(cpu_list(b"0-3,8-9\n"), Some(vec![0, 1, 2, 3, 8, 9]));
        assert_eq!(cpu_list(b"7"), Some(vec![7]));
        assert_eq!(cpu_list(b""), None);
        assert_eq!(cpu_list(b"3-1"), None);
        assert_eq!(cpu_list(b"0,x"), None);
    }

    #[test]
    fn boot_time_from_proc_stat() {
        assert!(boot_time(PROC_STAT).is_some_and(|t| t > 1_600_000_000));
        assert_eq!(boot_time(b"cpu 1 2 3\n"), None);
    }

    #[test]
    fn pss_in_bytes() {
        let rollup = include_bytes!("../tests/fixtures/pid_smaps_rollup");
        assert_eq!(smaps_pss(rollup), Some(317 * 1024));
        assert_eq!(smaps_pss(b"Rss: 12 kB\n"), None);
    }

    #[test]
    fn apps_from_cgroups() {
        let app = |b: &[u8]| cgroup_app(b);
        assert_eq!(
            app(include_bytes!("../tests/fixtures/pid_cgroup_scope")).as_deref(),
            Some("com.google.Chrome")
        );
        assert_eq!(
            app(include_bytes!("../tests/fixtures/pid_cgroup_service")).as_deref(),
            Some("org.kde.plasma-systemmonitor")
        );
        assert_eq!(
            app(include_bytes!("../tests/fixtures/pid_cgroup_flatpak")).as_deref(),
            Some("com.discordapp.Discord")
        );
        assert_eq!(
            app(include_bytes!("../tests/fixtures/pid_cgroup_session")),
            None
        );
        assert_eq!(
            app(b"0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-org.kde.kalendarac@autostart.service\n")
                .as_deref(),
            Some("org.kde.kalendarac")
        );
        assert_eq!(
            app(b"0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-steam.service\n")
                .as_deref(),
            Some("steam")
        );
        assert_eq!(app(b"0::/init.scope\n"), None);
        assert_eq!(app(b"0::/\n"), None);
        assert_eq!(app(b""), None);
    }

    #[test]
    fn net_dev_interfaces() {
        let all: Vec<_> = net_dev(NET_DEV).collect();
        assert_eq!(all.len(), 6);
        assert_eq!(all[0], (&b"lo"[..], 4022329104, 4022329104));
        assert_eq!(all[1], (&b"eno1"[..], 32509494703, 18151418315));
        assert_eq!(all[3], (&b"tailscale0"[..], 13735, 3290249));
        // Nothing guarantees a space after the colon.
        let tight = b"h1\nh2\nveth1234567:5 0 0 0 0 0 0 0 7 0 0 0 0 0 0 0\n";
        assert_eq!(net_dev(tight).next(), Some((&b"veth1234567"[..], 5, 7)));
        assert_eq!(net_dev(b"").count(), 0);
        assert_eq!(net_dev(b"h1\nh2\n  eth0: 12 3\n").count(), 0);
    }

    #[test]
    fn load_averages() {
        assert_eq!(
            loadavg(include_bytes!("../tests/fixtures/loadavg")),
            Some([0.99, 1.11, 0.78])
        );
        assert_eq!(loadavg(b"0.5 1\n"), None);
        assert_eq!(loadavg(b""), None);
    }

    #[test]
    fn diskstats_devices() {
        let all: Vec<_> = diskstats(include_bytes!("../tests/fixtures/diskstats")).collect();
        let names: Vec<_> = all.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            [
                &b"sda"[..],
                b"sda1",
                b"nvme0n1",
                b"nvme0n1p1",
                b"nvme0n1p2",
                b"nvme0n1p3",
                b"zram0"
            ]
        );
        assert_eq!(
            all[2].1,
            DiskStats {
                sectors_read: 2_357_389_014,
                sectors_written: 8_281_157_754,
                io_ticks: 14_128_109,
            }
        );
        assert_eq!(diskstats(b"").count(), 0);
        assert_eq!(diskstats(b" 8 0 sda 1 2 3\n").count(), 0);
    }

    #[test]
    fn mounts() {
        let all: Vec<_> = mountinfo(include_bytes!("../tests/fixtures/mountinfo")).collect();
        assert_eq!(all.len(), 33);
        assert_eq!(
            all[0],
            Mount {
                dev: b"0:35",
                mount_point: b"/",
                fstype: b"btrfs",
                source: b"/dev/nvme0n1p3",
            }
        );
        let home = all.iter().find(|m| m.mount_point == b"/home").unwrap();
        assert_eq!(home.dev, all[0].dev);
        let efi = all.iter().find(|m| m.mount_point == b"/boot/efi").unwrap();
        assert_eq!((efi.dev, efi.fstype), (&b"259:1"[..], &b"vfat"[..]));
        // No optional fields before the separator.
        let bare = b"36 25 8:1 / /mnt/My\\040Disk rw - ext4 /dev/sdb1 rw\n";
        let m = mountinfo(bare).next().unwrap();
        assert_eq!((m.fstype, m.source), (&b"ext4"[..], &b"/dev/sdb1"[..]));
        assert_eq!(unescape_mount(m.mount_point), b"/mnt/My Disk");
        assert_eq!(mountinfo(b"36 25 8:1 / /mnt rw\n").count(), 0);
    }

    #[test]
    fn mount_escapes() {
        assert_eq!(unescape_mount(b"/a\\011b\\134c\\012"), b"/a\tb\\c\n");
        // Not an escape: left as it is.
        assert_eq!(unescape_mount(b"/a\\9b\\04"), b"/a\\9b\\04");
        assert_eq!(unescape_mount(b"\\777"), b"\\777");
    }

    #[test]
    fn numbers() {
        assert_eq!(parse_u64(b"0"), Some(0));
        assert_eq!(parse_u64(b"18446744073709551615"), Some(u64::MAX));
        assert_eq!(parse_u64(b"18446744073709551616"), None);
        assert_eq!(parse_u64(b""), None);
        assert_eq!(parse_u64(b"12a"), None);
        assert_eq!(parse_i64(b"-20"), Some(-20));
        assert_eq!(single_u64(b"4871234\n"), Some(4_871_234));
        assert_eq!(single_i64(b"-128000\n"), Some(-128_000));
    }

    #[test]
    fn proc_stat_reads_every_thread() {
        let mut total = CpuTimes::default();
        let mut threads = Vec::new();
        proc_stat(PROC_STAT, &mut total, &mut threads).unwrap();
        assert_eq!(threads.len(), 24);
        assert!(total.total() > 0);
        // The aggregate is the sum of the threads, give or take the jiffies that pass while
        // the kernel writes the file.
        let close = |a: u64, b: u64| a.abs_diff(b) * 1000 < b;
        let user: u64 = threads.iter().map(|t| t.user).sum();
        assert!(close(user, total.user), "{user} vs {}", total.user);
        let idle: u64 = threads.iter().map(|t| t.idle).sum();
        assert!(close(idle, total.idle), "{idle} vs {}", total.idle);
    }

    #[test]
    fn proc_stat_reuses_its_buffer() {
        let mut total = CpuTimes::default();
        let mut threads = Vec::with_capacity(24);
        proc_stat(PROC_STAT, &mut total, &mut threads).unwrap();
        let ptr = threads.as_ptr();
        proc_stat(PROC_STAT, &mut total, &mut threads).unwrap();
        assert_eq!(ptr, threads.as_ptr());
        assert_eq!(threads.len(), 24);
    }

    #[test]
    fn proc_stat_rejects_garbage() {
        let mut total = CpuTimes::default();
        let mut threads = Vec::new();
        assert!(proc_stat(b"", &mut total, &mut threads).is_none());
        assert!(proc_stat(b"intr 1 2 3\n", &mut total, &mut threads).is_none());
    }

    #[test]
    fn load_between_samples() {
        let a = CpuTimes {
            user: 100,
            idle: 900,
            ..Default::default()
        };
        let b = CpuTimes {
            user: 150,
            idle: 950,
            ..Default::default()
        };
        assert_eq!(b.load_since(&a), 50.0);
        assert_eq!(a.load_since(&a), 0.0);
        // A counter that went backwards (CPU hot-unplug) doesn't panic.
        assert_eq!(a.load_since(&b), 0.0);
    }

    #[test]
    fn meminfo_values_in_bytes() {
        let m = meminfo(MEMINFO).unwrap();
        assert!(m.total > 0);
        assert!(m.available <= m.total);
        assert_eq!(m.total % 1024, 0);
        assert!(m.used() < m.total);
        assert_eq!(m.free, 1_537_060 * 1024);
        assert!(m.free <= m.available);
        assert!(meminfo(b"MemTotal: 1 kB\n").is_none());
    }

    #[test]
    fn pid_stat_plain() {
        let s = pid_stat(PID_STAT).unwrap();
        assert_eq!(s.comm, b"plasmashell");
        assert_eq!(s.minflt, 1_165_031);
        assert!(s.threads > 1);
        assert!(s.start_time > 0);
    }

    #[test]
    fn pid_stat_name_with_spaces() {
        let s = pid_stat(PID_STAT_SPACES).unwrap();
        assert_eq!(s.comm, b"UVM global queue");
        assert_eq!(s.ppid, 2);
        assert_eq!(s.state, b'S');
        assert_eq!(s.cpu_ticks, 2);
        assert_eq!(s.threads, 1);
        assert_eq!(s.start_time, 2471);
        assert_eq!(s.rss_pages, 0);
        assert_eq!(pid_stat(PID_STAT).unwrap().rss_pages, 89901);
    }

    #[test]
    fn pid_stat_name_with_parens() {
        let s = pid_stat(PID_STAT_PARENS).unwrap();
        assert_eq!(s.comm, b"a) b (c");
        assert_eq!(s.state, b'R');
        assert_eq!(s.nice, 0);
    }

    #[test]
    fn pid_stat_kernel_thread() {
        let s = pid_stat(PID_STAT_KTHREAD).unwrap();
        assert_eq!(s.comm, b"kthreadd");
        assert_eq!(s.ppid, 0);
        assert_ne!(s.flags & PF_KTHREAD, 0);
        assert_eq!(pid_stat(PID_STAT).unwrap().flags & PF_KTHREAD, 0);
    }

    #[test]
    fn pid_stat_truncated() {
        // A short buffer never yields a process.
        for len in 0..40 {
            assert!(pid_stat(&PID_STAT[..len]).is_none(), "len {len}");
        }
    }

    #[test]
    fn statm_resident_and_shared() {
        assert_eq!(statm(PID_STATM), Some((90577, 36356)));
        assert_eq!(statm(b"1 2"), None);
    }

    #[test]
    fn io_bytes() {
        assert_eq!(pid_io(PID_IO), Some((3_551_137_792, 114_675_712)));
        assert_eq!(pid_io(b""), None);
    }

    #[test]
    fn cpuinfo_model() {
        let info = b"processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: AMD Ryzen 9 7900X 12-Core Processor\n";
        assert_eq!(cpu_model(info), Some("AMD Ryzen 9 7900X 12-Core Processor"));
        assert_eq!(cpu_model(b""), None);
    }

    #[test]
    fn cpuinfo_cores() {
        let info = include_bytes!("../tests/fixtures/cpuinfo");
        assert_eq!(cpu_model(info), Some("AMD Ryzen 9 7900X 12-Core Processor"));
        assert_eq!(cpu_cores(info), Some(12));
        assert_eq!(cpu_cores(b"processor\t: 0\n"), None);
        // Two packages with the same core ids.
        let two = b"physical id\t: 0\ncore id\t: 0\nphysical id\t: 1\ncore id\t: 0\n";
        assert_eq!(cpu_cores(two), Some(2));
    }
}
