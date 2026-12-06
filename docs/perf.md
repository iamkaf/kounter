# Performance

Budgets are in BRIEF.md §3 and §4. Numbers are from the primary machine: Ryzen 9 7900X
(24 threads), RTX 4070 Ti Super, Fedora with Plasma 6.8 on Wayland, a busy desktop session
(browsers, editors, Docker, agents).

## How to measure

- `kounter-collector --measure <secs>` samples without D-Bus for `<secs>` with no client asking
  for processes, then again with one asking every tick, and prints the CPU time the collector
  used (`getrusage`, so it is the collector's own time and not affected by the rest of the
  desktop), the mean time per sample and its RSS.
- `cargo bench -p kounter-collector` benchmarks the parsers on fixture files and times live
  reads of `/proc` on the machine it runs on.
- For memory as systemd sees it, run the collector as a transient unit and read its cgroup:
  `systemd-run --user --unit=kounter-collector-test -p Type=dbus -p BusName=io.github.iamkaf.Kounter target/release/kounter-collector`,
  then `systemctl --user show kounter-collector-test -p MemoryCurrent`.

## M0: collector core (2026-12-06)

| | Budget | Measured |
|---|---|---|
| Collector CPU, widgets only (no process scan) | < 0.5% of one core | **0.018%** (0.18 ms per sample) |
| Collector CPU, app open (process scan every tick, ~790 processes, ~4,700 threads) | < 0.5% at ~500 processes | **0.77%** (7.8 ms per sample), ≈ 0.49% scaled to 500 processes |
| RSS | < 20 MB | **4.4 MB** (5.3 MB `VmRSS` with shared libraries) |
| Cgroup memory while scanning (includes kernel memory for open files) | | 8.0 MB: 1.3 MB anon, 6.4 MB kernel slab |
| Cgroup memory, widgets only | | 1.4 MB |

Repeat runs of the app-open case: 0.79%, 0.76%, 0.77%.

Mission Center comparison: not done yet. Mission Center and `pidstat` (sysstat) are not
installed on this machine.

### Where the time goes

Reading the processes' files is almost all of it, and almost all of that is kernel time
(user 0.09%, system 0.69% of one core in the app-open case). Timed per tick on the live
system:

| Step | Time per tick |
|---|---|
| `/proc/[pid]/stat` for every process | 4.1 ms |
| Listing `/proc` with `std::fs::read_dir` (since replaced) | 1.5 ms |
| `/proc/[pid]/statm` (only when RSS changed) | 0.9 ms |
| `/proc/[pid]/io` (own processes only) | 0.7 ms |
| First sight of new processes (uid, cmdline) | 0.2 ms |

`/proc/[pid]/stat` costs the kernel about 2.6 µs per process on average, more for processes
with many threads (dockerd: 644 threads, 16 µs) and for some kernel threads (up to 70 µs).
Nothing in procfs reports per-process CPU time more cheaply without root.

### What was changed, with numbers

1. **Per-process files held open.** Opening `/proc/[pid]/stat` costs more than generating
   it. Re-reading open files from offset 0 (live benchmark, 819 processes, warm):
   stat 6.1 → 1.6 ms, statm 4.3 → 0.65 ms, io 2.3 → 0.32 ms. A file of a process that
   exited fails with ESRCH even if the PID has been reused, so no stale data. The cost is
   two or three descriptors per process and the kernel memory behind them (6.4 MB above),
   and the collector raises its soft `RLIMIT_NOFILE` to the hard limit at startup.
2. **No `statm` or `io` for kernel threads**, and no `io` for other users' processes (it is
   unreadable anyway). Kernel threads are about a third of all processes.
3. **`statm` only when RSS changed.** `stat` already carries RSS; most processes are idle.
4. **`/proc` listed with `getdents64`** into a reused buffer on a held directory descriptor,
   instead of `read_dir`, which reopens the directory and allocates per entry. User time
   went from 0.14% to 0.09% of one core.
5. **Processes are scanned only on demand.** The scan runs while some client has called
   `Processes()` in the last 10 seconds (or three ticks, if longer). The panel widgets only
   read `Summary` and `Sparkline`, so with the app closed the collector costs 0.018% of a
   core, and it closes the per-process files. System metrics and their hour of history are
   always sampled. The trade-off: the first `Processes()` call after a quiet spell reports
   0% CPU for every process, as there is no earlier scan to measure against; the next tick
   fills it in.

### Parser benchmarks (fixtures)

| Parser | Time |
|---|---|
| `/proc/stat` (24 threads) | 2.74 µs |
| `/proc/meminfo` | 213 ns |
| `/proc/[pid]/stat` | 128 ns |
| `/proc/[pid]/statm` | 16 ns |
| `/proc/[pid]/io` | 56 ns |
