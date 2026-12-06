#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use kounter_collector::files::read_into;
use kounter_collector::parse::{self, CpuTimes};
use std::hint::black_box;

const PROC_STAT: &[u8] = include_bytes!("../tests/fixtures/proc_stat");
const MEMINFO: &[u8] = include_bytes!("../tests/fixtures/meminfo");
const PID_STAT: &[u8] = include_bytes!("../tests/fixtures/pid_stat");
const PID_STATM: &[u8] = include_bytes!("../tests/fixtures/pid_statm");
const PID_IO: &[u8] = include_bytes!("../tests/fixtures/pid_io");

fn parsers(c: &mut Criterion) {
    let mut total = CpuTimes::default();
    let mut threads = Vec::new();
    c.bench_function("parse /proc/stat", |b| {
        b.iter(|| parse::proc_stat(black_box(PROC_STAT), &mut total, &mut threads))
    });
    c.bench_function("parse /proc/meminfo", |b| {
        b.iter(|| parse::meminfo(black_box(MEMINFO)))
    });
    c.bench_function("parse /proc/[pid]/stat", |b| {
        b.iter(|| parse::pid_stat(black_box(PID_STAT)))
    });
    c.bench_function("parse /proc/[pid]/statm", |b| {
        b.iter(|| parse::statm(black_box(PID_STATM)))
    });
    c.bench_function("parse /proc/[pid]/io", |b| {
        b.iter(|| parse::pid_io(black_box(PID_IO)))
    });
}

/// Reading the live files, to see where a tick's time goes. Numbers depend on the machine.
fn live(c: &mut Criterion) {
    let pids: Vec<u32> = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    let mut group = c.benchmark_group(format!("live, {} processes", pids.len()));
    group.sample_size(20);
    group.bench_function("list /proc", |b| {
        b.iter(|| std::fs::read_dir("/proc").unwrap().flatten().count())
    });
    let mut buf = Vec::with_capacity(4096);
    let mut path = String::new();
    for file in ["stat", "statm", "io", "status"] {
        group.bench_function(format!("read every /proc/[pid]/{file}"), |b| {
            b.iter(|| {
                for pid in &pids {
                    path.clear();
                    use std::fmt::Write;
                    let _ = write!(path, "/proc/{pid}/{file}");
                    let _ = read_into(&path, &mut buf);
                }
            })
        });
    }
    for file in ["stat", "statm", "io"] {
        let mut files: Vec<_> = pids
            .iter()
            .filter_map(|pid| std::fs::File::open(format!("/proc/{pid}/{file}")).ok())
            .collect();
        group.bench_function(format!("pread every /proc/[pid]/{file}, kept open"), |b| {
            use std::os::unix::fs::FileExt;
            let mut buf = [0u8; 4096];
            b.iter(|| {
                for f in &mut files {
                    let _ = black_box(f.read_at(&mut buf, 0));
                }
            })
        });
    }
    group.finish();
}

/// One full sample, and the sensor reads on their own.
fn sample(c: &mut Criterion) {
    use kounter_collector::files::SysFile;
    use kounter_collector::sampler::Collector;
    let mut group = c.benchmark_group("live");
    group.sample_size(20);
    let mut collector = Collector::new(std::time::Duration::from_secs(1));
    collector.sample();
    group.bench_function("full sample", |b| b.iter(|| collector.sample()));
    let mut freq: Vec<SysFile> = (0..64)
        .filter_map(|i| {
            SysFile::open(format!(
                "/sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"
            ))
            .ok()
        })
        .collect();
    group.bench_function(format!("read {} scaling_cur_freq", freq.len()), |b| {
        b.iter(|| {
            for f in &mut freq {
                let _ = black_box(f.read());
            }
        })
    });
    let mut stat = SysFile::open("/proc/stat").unwrap();
    group.bench_function("read /proc/stat", |b| {
        b.iter(|| black_box(stat.read().unwrap().len()))
    });
    group.bench_function("list /proc", |b| {
        b.iter(|| std::fs::read_dir("/proc").unwrap().flatten().count())
    });
    group.finish();
}

criterion_group!(benches, parsers, live, sample);
criterion_main!(benches);
