use kounter_collector::config;
use kounter_collector::hwmon::{self, Sensors};
use kounter_collector::sampler::{self, Collector, MAX_TICK, MIN_TICK};
use kounter_collector::service::Service;
use kounter_proto::{BUS_NAME, OBJECT_PATH, sort, summary};
use std::process::ExitCode;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const USAGE: &str = "\
Usage: kounter-collector [--tick <ms>] [--dump | --measure <secs>]

Samples CPU, memory, disks, network, sensors and processes and serves them on
the session bus as io.github.iamkaf.Kounter.

  --tick <ms>   sampling interval, 250 to 5000 (default: the one saved in
                ~/.config/kounter/collector.conf by the app's settings, or 1000)
  --dump        take two samples, print what was read, and exit
  --measure <s> sample for <s> seconds without D-Bus, then print the CPU time
                the collector used (for docs/perf.md)
  --help        show this help
  --version     show the version";

struct Args {
    /// From `--tick`; otherwise the saved setting, otherwise 1 s.
    tick: Option<Duration>,
    dump: bool,
    measure: Option<u64>,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut args = Args {
        tick: None,
        dump: false,
        measure: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dump" => args.dump = true,
            "--measure" => {
                let secs = it.next().and_then(|v| v.parse().ok());
                args.measure = Some(secs.ok_or("--measure needs a number of seconds")?);
            }
            "--tick" => {
                let ms: u64 = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--tick needs a number of milliseconds")?;
                let tick = Duration::from_millis(ms);
                if !(MIN_TICK..=MAX_TICK).contains(&tick) {
                    return Err(format!(
                        "--tick must be between {MIN_TICK:?} and {MAX_TICK:?}"
                    ));
                }
                args.tick = Some(tick);
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(None);
            }
            "--version" | "-V" => {
                println!("kounter-collector {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    Ok(Some(args))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kounter-collector: {e}");
            return ExitCode::from(2);
        }
    };
    raise_fd_limit();
    let tick = args.tick.unwrap_or_else(|| {
        config::load_tick()
            .map_or(Duration::from_secs(1), |ms| {
                Duration::from_millis(u64::from(ms))
            })
            .clamp(MIN_TICK, MAX_TICK)
    });
    let result = if args.dump {
        dump(tick);
        Ok(())
    } else if let Some(secs) = args.measure {
        measure(tick, Duration::from_secs(secs));
        Ok(())
    } else {
        serve(tick)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kounter-collector: {e}");
            ExitCode::FAILURE
        }
    }
}

fn serve(tick: Duration) -> zbus::Result<()> {
    let collector = Arc::new(Mutex::new(Collector::new(tick)));
    let tick_changed = Arc::new(Condvar::new());
    let mut saved_peak = config::load_net_peak();
    lock(&collector).set_net_peak(saved_peak);
    // Take a first sample before claiming the name, so no client ever sees an empty summary.
    lock(&collector).sample();

    let conn = zbus::block_on(
        zbus::connection::Builder::session()
            // One collector per session: a second one fails here rather than taking the name
            // and leaving the first sampling for nobody.
            .allow_name_replacements(false)
            .replace_existing_names(false)
            .name(BUS_NAME)
            .serve_at(
                OBJECT_PATH,
                Service::new(collector.clone(), tick_changed.clone()),
            )
            .build(),
    )?;
    let iface = zbus::block_on(conn.object_server().interface::<_, Service>(OBJECT_PATH))?;
    eprintln!("kounter-collector: serving {BUS_NAME}, sampling every {tick:?}");

    // Between `block_on` calls, zbus's helper thread runs the connection and answers calls.
    let mut last = Instant::now();
    loop {
        let (seq, peak) = {
            let mut c = wait_for_tick(lock(&collector), &tick_changed, &mut last);
            c.sample();
            (c.seq(), c.net_peak())
        };
        // A download climbs to its top speed over several ticks: write only when the peak
        // has risen by a tenth since it was last written, so that is a handful of writes.
        if peak.0 > saved_peak.0 * 1.1 || peak.1 > saved_peak.1 * 1.1 {
            match config::save_net_peak(peak) {
                Ok(()) => saved_peak = peak,
                Err(e) => eprintln!("kounter-collector: could not save the network peak: {e}"),
            }
        }
        match zbus::block_on(Service::tick(iface.signal_emitter(), seq)) {
            Ok(()) => {}
            // The socket is gone: the session is ending, and there is no one left to serve.
            Err(zbus::Error::InputOutput(e)) => {
                eprintln!("kounter-collector: the session bus went away ({e}); exiting");
                if peak != saved_peak {
                    let _ = config::save_net_peak(peak);
                }
                return Ok(());
            }
            Err(e) => eprintln!("kounter-collector: emitting Tick failed: {e}"),
        }
    }
}

/// Recompute the deadline whenever SetTick wakes the sampler, even mid-sleep.
fn wait_for_tick<'a>(
    mut c: MutexGuard<'a, Collector>,
    changed: &Condvar,
    last: &mut Instant,
) -> MutexGuard<'a, Collector> {
    loop {
        let now = Instant::now();
        let next = *last + c.tick();
        if next <= now {
            // Keep fixed deadlines, but don't play catch-up after a long stall.
            *last = if next + c.tick() <= now { now } else { next };
            return c;
        }
        (c, _) = changed
            .wait_timeout(c, next - now)
            .unwrap_or_else(|e| e.into_inner());
    }
}

/// The sampler keeps two or three files open per process. systemd starts services with a soft
/// limit of 1024 descriptors, too few on a busy desktop, so raise it to the hard limit.
fn raise_fd_limit() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `lim` is a valid rlimit for both calls to read and write.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur < lim.rlim_max {
            lim.rlim_cur = lim.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }
}

fn lock(c: &Mutex<Collector>) -> MutexGuard<'_, Collector> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

fn dump(tick: Duration) {
    let mut c = Collector::new(tick);
    let started = Instant::now();
    c.sample();
    // Asking for processes starts the scans, with this as the baseline.
    let _ = c.processes(sort::CPU, "", 1);
    let first = started.elapsed();
    std::thread::sleep(tick);
    let started = Instant::now();
    c.sample();
    let second = started.elapsed();

    println!("{}", c.describe());
    println!("sample took {first:?} (first, cold caches), {second:?} (second)\n");

    let mut s: Vec<_> = c.summary().into_iter().collect();
    s.sort_by(|a, b| a.0.cmp(&b.0));
    for (k, v) in &s {
        println!("{k:>18}  {}", **v);
    }

    print!("\n{:>18} ", "per thread %");
    for (i, load) in c.thread_load().iter().enumerate() {
        if i > 0 && i % 12 == 0 {
            print!("\n{:>18} ", "");
        }
        print!(" {load:5.1}");
    }
    println!("\n");

    let shown = 15;
    println!(
        "{:>8} {:>8} {:>6} {:>6} {:>10} {:>10} {:>5} {:>4}  name",
        "pid", "ppid", "state", "cpu%", "memory", "disk/s", "gpu%", "thr"
    );
    let rows = c.processes(sort::CPU, "", shown).unwrap_or_default();
    for p in rows {
        let disk = if p.disk < 0.0 {
            "—".to_owned()
        } else {
            bytes(p.disk as u64)
        };
        let gpu = if p.gpu < 0.0 {
            "—".to_owned()
        } else {
            format!("{:.0}", p.gpu)
        };
        println!(
            "{:>8} {:>8} {:>6} {:>6.1} {:>10} {:>10} {:>5} {:>4}  {}",
            p.pid,
            p.ppid,
            p.state as char,
            p.cpu,
            bytes(p.memory),
            disk,
            gpu,
            p.threads,
            p.name
        );
    }

    println!(
        "\n{:>10} {:>10} {:>10} {:>6}  model",
        "disk", "size", "read/s", "busy%"
    );
    for d in c.disks() {
        println!(
            "{:>10} {:>10} {:>10} {:>6.1}  {}  (write/s {})",
            d.name,
            bytes(d.size),
            bytes(d.read as u64),
            d.busy,
            d.model,
            bytes(d.write as u64)
        );
    }

    let started = Instant::now();
    let filesystems = sampler::filesystems();
    let took = started.elapsed();
    println!(
        "\n{:>14} {:>8} {:>10} {:>10}  mounts  (read in {took:.2?})",
        "filesystem", "type", "used", "total"
    );
    for f in filesystems {
        println!(
            "{:>14} {:>8} {:>10} {:>10}  {}",
            f.device,
            f.fstype,
            bytes(f.used),
            bytes(f.total),
            f.mounts.join(" ")
        );
    }

    println!(
        "\n{:>12} {:>8} {:>8} {:>10} {:>10} {:>10} {:>10}  addresses",
        "interface", "kind", "state", "down/s", "up/s", "rx", "tx"
    );
    for i in c.interfaces() {
        println!(
            "{:>12} {:>8} {:>8} {:>10} {:>10} {:>10} {:>10}  {}",
            i.name,
            i.kind,
            i.state,
            bytes(i.down as u64),
            bytes(i.up as u64),
            bytes(i.rx_total),
            bytes(i.tx_total),
            i.addresses.join(" ")
        );
    }

    let mut hwmon = Sensors::new(hwmon::HWMON);
    let started = Instant::now();
    let _ = hwmon.read(Instant::now());
    let cold = started.elapsed();
    let started = Instant::now();
    let mut sensors = hwmon.read(Instant::now());
    let warm = started.elapsed();
    sensors.extend(c.gpu_sensors());
    hwmon::sort(&mut sensors);
    println!(
        "\n{} sensors (hwmon read in {cold:.2?} the first time, finding the chips; then {warm:.2?})",
        sensors.len()
    );
    for s in sensors {
        let high = if s.high < 0.0 {
            String::new()
        } else {
            format!("  (high {})", s.high)
        };
        println!(
            "{:>40}  {:<12} {:<11} {:>9.3}{high}  {}",
            s.chip, s.label, s.kind, s.value, s.id
        );
    }
}

/// Measure the collector's own CPU use over `length`, first with no client asking for
/// processes (only panel widgets connected), then with one asking every tick (the app open).
fn measure(tick: Duration, length: Duration) {
    let mut c = Collector::new(tick);
    c.sample();
    for want_processes in [false, true] {
        let before = cpu_time();
        let started = Instant::now();
        let mut longest = Duration::ZERO;
        let mut ticks = 0u32;
        let mut next = Instant::now() + tick;
        while started.elapsed() < length {
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
            next += tick;
            let t = Instant::now();
            c.sample();
            if want_processes {
                // What the app costs: one call per tick, as it refreshes its table.
                let _ = c.processes(sort::CPU, "", 50);
            }
            longest = longest.max(t.elapsed());
            ticks += 1;
        }
        let (user, system) = cpu_time() - before;
        let wall = started.elapsed().as_secs_f64();
        let pct = |d: Duration| d.as_secs_f64() * 100.0 / wall;
        let s = c.summary();
        // Variants print with their type ("uint32 812"); keep the number.
        let get = |k| {
            s.get(k)
                .map(|v| format!("{}", **v))
                .and_then(|v| v.rsplit(' ').next().map(str::to_owned))
                .unwrap_or_default()
        };
        println!(
            "{}: {ticks} samples over {wall:.0} s at {tick:?}, {} processes, {} threads\n  \
             cpu {:.3}% of one core (user {:.3}%, system {:.3}%)\n  \
             mean sample {:.2} ms, longest {longest:.2?}, rss {} KiB",
            if want_processes {
                "app open (processes scanned)"
            } else {
                "widgets only"
            },
            get(summary::PROCESSES),
            get(summary::THREADS),
            pct(user + system),
            pct(user),
            pct(system),
            (user + system).as_secs_f64() * 1000.0 / f64::from(ticks.max(1)),
            get(summary::COLLECTOR_RSS).parse::<u64>().unwrap_or(0) / 1024,
        );
    }
}

/// User and system CPU time this process has used.
fn cpu_time() -> CpuTime {
    // SAFETY: an all-zero rusage is valid, and getrusage only writes to it.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `ru` is a valid rusage to write to.
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    let d = |t: libc::timeval| {
        Duration::from_secs(t.tv_sec as u64) + Duration::from_micros(t.tv_usec as u64)
    };
    CpuTime(d(ru.ru_utime), d(ru.ru_stime))
}

#[derive(Clone, Copy)]
struct CpuTime(Duration, Duration);

impl std::ops::Sub for CpuTime {
    type Output = (Duration, Duration);
    fn sub(self, rhs: Self) -> Self::Output {
        (self.0.saturating_sub(rhs.0), self.1.saturating_sub(rhs.1))
    }
}

fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorter_tick_wakes_the_current_wait() {
        let collector = Mutex::new(Collector::new(MAX_TICK));
        let changed = Condvar::new();
        std::thread::scope(|scope| {
            // The setter can only take the lock once wait_for_tick is asleep.
            let c = lock(&collector);
            let start = Instant::now();
            let mut last = start - MIN_TICK;
            scope.spawn(|| {
                lock(&collector).set_tick(MIN_TICK);
                changed.notify_one();
            });
            let c = wait_for_tick(c, &changed, &mut last);
            assert_eq!(c.tick(), MIN_TICK);
            assert!(start.elapsed() < MAX_TICK - MIN_TICK);
        });
    }
}
