# Performance

Budgets (targets, not guarantees): the collector at 1 Hz with about 500 processes under 0.5%
of one core and under 20 MB RSS; the app under 1% of one core while visible at 1 Hz, and its
first frame under 200 ms cold. Numbers are from the primary machine: Ryzen 9 7900X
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

Mission Center comparison: see M5.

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

## M1: app shell and Overview (2026-12-06)

Measured with the release build: the app open on the Overview at 1 Hz, a collector running
beside it, the window in view. The display runs at scale 1. The GPU work goes to the RTX
4070 Ti Super.

| | Budget | Measured |
|---|---|---|
| App first frame | < 200 ms cold | **325 ms** warm (3 runs: 377, 324, 327 ms), **800 ms** on the first run after a build |
| App CPU, visible, 1 Hz | < 1% of one core | **0.50%** (30 s, `/proc/[pid]/stat`) |
| App RSS | | 198 MiB, most of it the NVIDIA driver's mappings; 42 threads |
| Collector CPU, widgets only (now with network) | < 0.5% | **0.028%** (was 0.018%; `/proc/net/dev` costs the kernel about 50 µs per read) |
| Collector CPU, app open (~830 processes, a build running) | < 0.5% at ~500 processes | **0.96%** (0.87% measured from outside while the app ran) |

For the comparison with Mission Center, see M5.

### Where the first frame goes

`KOUNTER_TIMING=1 kounter` prints each step of startup on stderr. A warm start:

| Step | Ends at |
|---|---|
| GPUI platform up (Wayland connection) | 15 ms |
| gpui-component, fonts, theme | 17 ms |
| GPUI creates the window: wgpu instance, adapter and device, surface | 258 ms |
| Kounter's view and gpui-component's `Root` built | 297 ms |
| First frame | 324 ms |
| First data from the collector applied | 327 ms |

Window creation is three quarters of it, and none of it is Kounter's code. GPUI builds a
wgpu instance with the Vulkan and GL backends, lists every adapter, and creates a device on
each candidate until one can configure the window's surface. Restricting the Vulkan loader
to one driver shows where the time goes (`VK_LOADER_DRIVERS_SELECT`, for diagnosis only):

| Drivers the Vulkan loader may load | Window created at |
|---|---|
| All (NVIDIA, RADV, llvmpipe, …) | 245–251 ms |
| NVIDIA only | 218–230 ms |
| RADV only | 134–147 ms |

So the NVIDIA driver's device creation alone takes about 200 ms. On this machine the 200 ms
budget can't be met by anything in Kounter. What Kounter adds after the window exists is
about 70 ms. The collector's first answer, with the whole hour of history, arrives a few
milliseconds after the first frame, so the second frame already has real graphs.

### How the app keeps its cost down

- The window is drawn before the first data arrives, which is fetched on GPUI's background
  executor; only applying it happens on the main thread.
- The whole hour of history is fetched once at startup and again only after a missed tick
  (hidden window, restarted collector); each tick appends one value.
- Graphs are one `canvas` element each, painting one path (plus one for the area) straight
  from the samples, averaged down to about one point per two pixels for the 1 h range.
- While the compositor reports the window as hidden (xdg-shell `suspended`, e.g.
  minimized or on another virtual desktop), the app makes no D-Bus calls, so the collector
  stops scanning processes ten seconds later. Checked on KWin 6.8.2 with
  `tools/window-test.py`: 9 calls in 5 s while shown, none in 8 s while minimized, and calls
  again within a tick of being restored.
- One view re-renders per tick. At 1 Hz everything on the Overview changes every tick, so
  splitting it into entities would not save work yet.

## M2: Processes screen (2026-12-06)

Measured on the development machine (Ryzen 9 7900X, RTX 4070 Ti SUPER, KWin 6.8.2) with
`tools/window-test.py --measure`: release builds, the Processes screen open in a 1120×860
window, the pointer off the table so rows update, 30 s.

| What | Budget | Measured |
|---|---|---|
| App on the Processes screen (about 720 processes, all fetched every tick, plus the selected process's details) | under 1% of a core | 0.57% |
| Collector while the app shows the Processes screen | under 0.5% at ~500 processes | 0.60% at ~720 processes (about 0.42% scaled to 500) |

- The app asks for every process each tick (`Processes("cpu", filter, 0)`) and sorts, lays out
  the tree and filters on its own side; the collector filters by name and command line. At
  this size the D-Bus round trip doesn't show in the app's CPU use, so a binary socket for
  the app alone isn't needed.
- `ProcessDetail` reads `smaps_rollup` and lists `/proc/[pid]/task` for the one process asked
  about, once a tick. (Since 0.6.3 `smaps_rollup` is read at most every 5 s per process; see
  [0.6.3](#063-2026-12-12).) The 60 s CPU history is kept only for processes asked about in the last
  10 s, and dropped when they exit.
- A process's app comes from its cgroup (`app-<id>-<random>.scope` or `app-<id>@….service`),
  read when the collector first sees the process and again on every scan for its first five
  seconds, since a launcher moves a new app into its scope just after starting it.
- Mission Center comparison: see M5.

## M3: GPU (2026-12-07)

NVIDIA through NVML (`nvml-wrapper`, which loads `libnvidia-ml.so` at run time; without the
driver the collector carries on without GPU keys). Driver 615.71.09, RTX 4070 Ti SUPER.

| What | Budget | Measured |
|---|---|---|
| Collector, widgets only (system metrics and GPU every tick, no process scan) | under 0.5% of a core | 0.069% (0.69 ms per sample; 0.018% before NVML) |
| Collector, app open (process scan with per-process GPU use) | under 0.5% at ~500 processes | 0.71% at ~630 processes (`--measure 20`) |
| Collector RSS | under 20 MB | **about 30 MB: over budget.** 4–5 MB is Kounter; `nvmlInit` itself allocates about 20 MB of anonymous memory and maps `libcuda` (4.7 MB resident) |
| App and collector, Processes screen open, real window (`window-test.py --measure`) | app under 1% | app 0.67%, collector 0.73% at ~640 processes |

- The RSS overrun is all NVML's: RSS goes from 2.4 MB to 27.9 MB across the `nvmlInit()` call
  alone, before any device is touched, and `NVML_INIT_FLAG_NO_ATTACH` doesn't change it (it
  also hides the device). Reading an NVIDIA card's load, clocks and power has no other
  interface without root (`/sys/class/drm` has none of it for the proprietary driver), and
  the GPU history must be kept all the time, so NVML stays loaded. A collector without an
  NVIDIA card stays at about 5 MB.
- Per call, timed live: utilization, temperature, power, clocks and the encoder take 0.3–0.9 µs
  each, memory 81 µs, the fan **520 µs**. The fan changes slowly, so it is read every fifth
  tick; that took the widgets-only cost from 0.156% to 0.069%.
- Per-process use: the graphics and compute process lists (0.2 ms together) give the processes
  that have the card open and their video memory; `nvmlDeviceGetProcessUtilization` (1.1 ms)
  gives SM load samples since the last call, averaged per process. Both run only during
  process scans, i.e. while the app asks for processes.
- Checked against `nvidia-smi pmon` during a short NVENC encode: the collector gave ffmpeg 2%
  (pmon: SM 1%, encoder 49%), and the card's encoder load as 50%. The GPU column is SM (3D
  and compute) load, like the card's "load"; encoder load shows on the card only.

## M4: Plasma widget (2026-12-07)

The widget polls `Summary()` and one `Sparkline()` (two for network) per collector tick, and
only while its popup is open also `History()`, `PerThreadLoad()` and `Processes(…, 3)`. It
never makes the collector scan processes while it sits on the panel. (Since 0.6.3 a CPU widget
with per-thread bars also asks `PerThreadLoad()` each tick, and a widget whose collector
stopped answering asks only `Summary()`, backing off to once every 30 s.)

| What | Measured |
|---|---|
| `plasmawindowed io.github.iamkaf.kounter` (the widget in a window of its own, so this includes drawing a window every second), 20 s | 0.50% of a core |
| Collector meanwhile | 0.05% (no process scan) |

- Drawn with QtQuick Shapes (`PathPolyline`, `PathAngleArc`) and the curve renderer; no
  `Canvas`.
- A `Shape` takes its implicit size from its path's bounding box. Placed directly in a
  layout, with a path that follows the item's size, that never settles and hangs the scene;
  the sparklines therefore always fill a plain sized `Item`.
- Mission Center comparison: see M5.

## M5: Polish and packaging (2026-12-07)

### Update rate

The rate is the collector's (`SetTick`, saved in `~/.config/kounter/collector.conf`); the
history rings resize to keep an hour at any rate. `--measure 20`, about 620 processes:

| Tick | Widgets only (no process scan) | App open (process scan) | RSS |
|---|---|---|---|
| 250 ms | 0.31% | 2.70% | 31 MB |
| 1 s (default) | 0.07% | 0.71% | 30 MB |
| 5 s | 0.01% | 0.17% | 30 MB |

Cost is linear in the rate: a process scan is about 7 ms of CPU whatever the tick. 250 ms
is offered for watching something closely, not as a setting to leave on.

### Tray

`kounter-tray` (three StatusNotifierItems: CPU, memory, GPU, each redrawn every tick from
`Summary()` and a five-sample `History()`), 30 s at 1 s: **0.17%** of a core, 9 MB RSS;
the collector meanwhile 0.10% (no process scan).

### Against Mission Center

Mission Center 1.2.0 (Flathub, installed for the test with `flatpak install --user` and
removed afterwards) on its default Performance page, against Kounter on its Overview, both
windows open and on screen, 30 s each at a 1 s update, CPU time read from
`/proc/[pid]/stat` (sum of every process of each):

| | CPU, % of one core | RSS |
|---|---|---|
| Mission Center (`missioncenter` 2.70%, `missioncenter-magpie` gatherer 8.40%) | **11.10%** | 339 + 139 MB |
| Kounter (`kounter` 0.50%, `kounter-collector` 0.77%, scanning processes for the Overview's table) | **1.27%** | 198 + 31 MB |

About nine times less CPU, three quarters of Mission Center's in its gatherer. Mission
Center's other pages weren't measured.

### Real window

`tools/window-test.py --measure` with the settings, accent watcher and tick-following graphs
in: 19/19 checks pass; Processes screen for 30 s, app 0.63%, collector 0.70%.

### Accent

The app polls kdeglobals' modification time every 2 s while the window is shown and re-reads
the file only when it changes: a `stat` call, nothing measurable.

## Many processes: against Plasma's System Monitor (2026-12-07)

`tools/freeze-test.py`: System Monitor 6.8.2 on its Processes page (every process, one list)
and Kounter on its Processes screen in the flat view, side by side at 960×1034 each, with the
pointer over neither. The script starts idle `sleep` processes in steps, then ends all 10,000
at once.

System Monitor answers D-Bus on its UI thread, so the script reads a property from it every
100 ms: a reply that takes longer is time its window was frozen. Kounter answers D-Bus on
another thread, so for both apps the script also records the CPU time of the UI thread (the
thread whose id is the process id) every second.

| Processes | System Monitor: longest reply | replies over 100 ms, summed | its UI thread, busiest second | Kounter's UI thread, busiest second | collector, average |
|---|---|---|---|---|---|
| 667 | 0.07 s | 0 of 20 s | 9% | 1% | 0.8% |
| 2,660 | 0.32 s | 2.1 of 30 s | 36% | 1% | 3.2% |
| 5,661 | 0.61 s | 5.5 of 30 s | 67% | 1% | 5.8% |
| 10,660 | 0.95 s | 7.3 of 30 s | 78% | 1% | 10.4% |
| 10,000 exit at once | 6.83 s | 6.8 of 15 s | 100% | 1% | 1.2% |

System Monitor stalls at each refresh, longer the more processes there are, and locks up for
seconds when many go away at once. Starting 300 short-lived processes a second (10,500 over
35 s, like a build) did not stall either app, so the script leaves that out. Kounter's
collector grows with the process count (10% of a core at 10,660, from 0.8%); the app does not.

## Disks, filesystems, interfaces and sensors (2026-12-07)

New readings: `MemFree`, load averages and uptime in `Summary()`; disk read and write rates
(with history); and `Disks()`, `Filesystems()`, `Interfaces()` and `Sensors()`.

| What | Before | After |
|---|---|---|
| Collector, widgets only (`--measure 30`, two runs) | 0.078%, 0.069% | 0.092%, 0.080% |
| Collector, app open (~670 processes) | 0.839%, 0.837% | 0.790%, 0.884% |
| RSS | 29–31 MB | 30–31 MB |

The differences are within run-to-run noise. Each tick now also reads `/proc/diskstats`
(7.3 µs) and `/proc/loadavg` (1.1 µs), both held open; uptime comes from
`clock_gettime(CLOCK_BOOTTIME)`, the clock `/proc/uptime` reads, so there's no file.

Read when called, so they cost nothing while nobody asks:

| Call | In process | Over D-Bus (`busctl`, best of 8) |
|---|---|---|
| `Summary()`, for scale | | 2.8 ms (mostly starting `busctl`) |
| `Filesystems()`: `mountinfo`, 4 filesystems, a `statvfs` each | 0.13–0.18 ms | 2.7 ms |
| `Sensors()`: 12 hwmon inputs and the GPU's 2 | 4.4–21.5 ms (first call 9–29 ms, finding the chips) | 13.1 ms |

- Almost all of `Sensors()` is four inputs waiting on hardware: the NVMe drive's two
  temperatures (an admin command each, about 1.3 ms) and the two DDR5 modules' (`spd5118`,
  I²C, about 1.5 ms each). The other inputs take 1–4 µs. The four slow reads use about
  0.26 ms of CPU; the rest is waiting, and it varies with what else is on the bus.
- So `Sensors()` doesn't hold the collector's lock: the sampler never waits for a sensor.
  The inputs are found once and held open; the hwmon tree is walked again every 60 s (for
  chips that appear later) or when an input stops reading.
- The GPU's temperature and power in `Sensors()` are the last tick's NVML readings, not new
  calls.

### Disks and interfaces on every page

The app asks for `Disks()` and `Interfaces()` on every tick, whatever the page, so each
disk's and interface's graph is already drawn when its page opens. `Sensors()` stays on the
Sensors page. Measured on a private bus with the release collector, calling the methods with
`busctl` once a second for 30 s and reading the collector's CPU time from
`/proc/[pid]/schedstat`:

| Calls each second | Run 1 | Run 2 |
|---|---|---|
| `Summary()` | 0.091% | 0.094% |
| `Summary()`, `Disks()`, `Interfaces()` | 0.086% | 0.083% |

No difference beyond noise. Over D-Bus, `Disks()` and `Interfaces()` take 2.7–2.8 ms with
`busctl` (best of 8), the same as `Summary()`: almost all of it is starting `busctl`.

## Official GPUI and the redesigned app (2026-12-11)

Use the screenshot example with synthetic data to separate UI work from collector and
D-Bus latency. For example, run this from the checkout with a scratch config directory.

```sh
XDG_CONFIG_HOME="$(mktemp -d)" KOUNTER_TIMING=1 cargo run --locked -p kounter \
    --features test-support --example screenshot -- target/overview.png --page overview
```

At 1280×960 and 2× scale, all nine pages produced byte-identical PNGs
before and after the framework change. These are debug builds. Each
invocation reports the median wall time of 101 forced draws on the UI thread, excluding
startup, screenshot capture and PNG encoding. The baseline uses the same timing block
backported to `95d7c8e`. The intermediate build is `3966f5c`.

For each page, rotate the order of the three builds across three rounds. The table
shows the median of each build's three runs in milliseconds.

| Page | gpui-pre 0.3.15 | GPUI 0.3.0, original UI | GPUI 0.3.0, new UI |
|---|---:|---:|---:|
| Overview | 18.8 | 13.3 | 13.8 |
| Processes | 24.3 | 24.2 | 23.3 |
| CPU | 30.2 | 20.8 | 22.4 |

The machine was compiling other projects throughout. Scheduling delays affect these
numbers, so small differences are inconclusive. In a separate smoke test the installed
0.3.0 and local 0.4.0 release builds both reached the first frame and accepted a second
launch in all three trials. Median startup took 904 and 699 ms respectively under
Xvfb on a private session bus without a collector. Xvfb lacked DRI3 acceleration.
These measurements do not establish the cold Wayland startup or steady-state CPU
budgets above.

The 0.4.0 collector also refreshes `statm` when the minor fault count changes. A
copy-on-write fault can change the private share at constant RSS. The new check uses
the existing `stat` read and skips `statm` when both values are stable. This case is
covered by fixtures. The historical live process-scan measurements predate this fix.

## Shared timeline and process inspector, 0.5.0 (2026-12-11)

The Overview records only the selected ranking while the page is open. At the
fastest tick, the buffer holds 240 samples of up to 16 processes each. Pausing
takes one in-memory copy of the plotted series. Neither feature adds a collector
request. The plots preserve minima and maxima when reducing dense series. Grid
lines and usage bars are painted directly to reduce layout work.

For the comparison, build both versions with the 0.5.0 screenshot example so the
synthetic readings match. Run the debug example at 1280×960 and 2× scale with
`KOUNTER_TIMING=1` and `--page overview`, `--page processes` or `--page cpu`.
Alternate which version goes first over three rounds. Each cell is the median of
three runs of 101 forced redraws, in milliseconds on the UI thread.

| Page | 0.4.0 | 0.5.0 |
|---|---:|---:|
| Overview | 11.4 | 10.3 |
| Processes | 17.4 | 14.6 |
| CPU | 21.7 | 17.6 |

Individual runs varied substantially under desktop load. For example, Processes
ranged from 11.4 to 18.1 ms on 0.4.0 and 10.9 to 20.5 ms on 0.5.0. The medians
show no consistent slowdown across the three pages. This test excludes capture,
PNG encoding, collector traffic and GPU presentation. It cannot establish a
speedup or the live CPU budget.

## Compact desktop layout, 0.6.0 (2026-12-11)

Compared with 0.5.0 on the same machine, alternating build order over three
rounds. Both debug examples used the same synthetic readings, a 1280×960 window
and 2× scale. The new opening size is 1040×740. For each page, run the screenshot
example with `KOUNTER_TIMING=1` and `--page` set to the page name. Values below
are medians of three runs of 101 forced UI draws, in milliseconds.

| Page | 0.5.0 | 0.6.0 |
|---|---:|---:|
| Overview | 7.58 | 7.14 |
| Processes with inspector | 10.65 | 11.24 |
| CPU | 14.46 | 13.62 |

Processes took 0.59 ms longer at the median. Its individual runs ranged from
10.38 to 10.73 ms on 0.5.0 and from 10.36 to 13.71 ms on 0.6.0. This comparison
measures UI thread wall time. It excludes startup, GPU presentation, image
encoding and the live collector. No live Plasma CPU measurement was taken.

## 0.6.3 (2026-12-12)

Changes that affect cost, from the 11 Dec audit. None was measured again for this release; the
numbers above are from before them.

- **Slow reads off the bus thread.** zbus answers every method on one thread, so a slow
  `Sensors()` (an NVMe or DDR5 sensor waiting on hardware, see above) or `Filesystems()` (a
  hung network mount's `statvfs`) held up every other call, `Summary()` included.
  `Sensors()`, `Filesystems()` and `ProcessDetail()` now run on a thread of their own. If a
  sensor or filesystem read takes longer than 3 s, its caller gets an error, and later calls
  fail at once until the stuck read returns, so a dead mount costs one blocked thread, not
  one per tick. The app shows no sensors or filesystems for that while.
- **PSS cached.** `smaps_rollup` walks the process's whole address space, the costliest read
  in `ProcessDetail()` for a big process. Its PSS is now kept for 5 s per process
  (keyed by PID and start time), so a selected process costs one walk every five ticks at
  the 1 s rate, not one a tick.
- **Sensors keep reading.** An input that fails (a chip asleep, an input that never reads) no
  longer drops the readings that worked; the tree is walked again at most every 5 s.
- **Widget.** The CPU widget asks `PerThreadLoad()` only for per-thread bars or the open
  popup. After a failed `Summary()` it asks for nothing else, waiting 2, 4, 8… up to 30 s
  between tries, instead of five calls a tick to a collector that isn't there.
- **App.** Ticks that arrive while a fetch is still running are dropped together and followed
  by one fetch, rather than one queued fetch each, so a slow fetch can't leave the app
  behind.
- **Re-timing history.** Changing the update rate re-times the hour of history to the new
  rate (taking each slot's peak) instead of cutting it, so the graphs keep their span.

## Measuring a live window off the desktop

Build with `cargo build --release --locked` and run `tools/measure.py`. It starts a
fresh collector and real window for each trial, using temporary configuration
and state, a private bus without activation, and a 1280×960 Xvfb display. It
uses Ctrl+2 and Ctrl+3 on that display and checks the requests for the full
process list and per-thread history before measuring Processes and CPU. Leave
the window at its opening size. Xvfb lacks DRI3 on this machine. Its rendering
path and refresh loop differ from Plasma on Wayland, so compare like with like.

By default, take three 30 s runs per view at 1 Hz and report the median of
each column. Use `--bin target/before target/release` for alternating builds
(each directory needs both binaries), `--pages overview processes` for a subset,
and `--tick 250` to exercise the fastest rate. First data is timed from launching
the app to its first Overview update with the collector already serving.
After three seconds of warm-up, sample the app and collector trees, excluding
the X server, bus and measurement script. CPU is summed process CPU time as
a percentage of one core. RSS is summed every 250 ms, with the maximum and
the median of the second half reported as peak and steady. Short-lived
children or memory spikes between samples can be missed. The kernel here
doesn't expose wakeup counts. Voluntary context switches per second, summed
over threads, are a proxy and include waits unrelated to timers.

### Process file reads

On this busy desktop, three 20 s runs of the 0.6.0 release at 1 Hz gave
4.08% of a core on Overview, 4.82% on Processes and 4.57% on CPU, including
the collector. Processes was the busiest of the three. Load varied enough
to warrant alternating binaries for the final comparison.

To isolate the process scan, run old and new release collectors side by side
on separate private buses at 250 ms. Request the top 16 processes, allow
1.4 s to warm up, renew the request and measure the next 32 scans without
other calls. Alternate launch order. Median of three 8 s intervals with
about 920 processes, using the process CPU clock and the change in
`/proc/PID/io`'s `syscr` divided by 32:

| Collector | CPU, % of one core | Read calls per scan |
|---|---:|---:|
| 0.6.0 | 7.67 | 3,588 |
| Skip EOF probes for complete PID records | 7.26 | 1,889 |

The difference is one read per complete `stat`, `statm` or `io` record.
Full buffers and partial lines still take the longer path. The two collectors
reported the same 40 summary keys, hardware totals, device lists and sample
counts. Independent live samples a few milliseconds apart differ on active
processes. The tests also check exact bytes on the same files.

### Paused Overview

`tools/measure.py --pages paused --tick 250 --seconds 8` presses Space after
first data. Median app CPU over three runs fell from 11.38% to 0.79% of a
core when the plots and ranking were both frozen. Combined voluntary switches
fell from 451/s to 318/s. These short trials ran during heavy compilation, so
the exact CPU cost varies. The app still receives and applies every tick for
resume. A historical point without a recorded ranking still redraws the
comparison with the current values, and a change in collector status redraws too.

### Hidden window

With the window unmapped on Xvfb, let the collector's 10 s process demand
expire, then measure for 8 s at the 250 ms tick. Before and after dropping
the feed and accent tasks while hidden, the median of three runs went from
144 to 119 voluntary switches/s combined, and from 0.23% to 0.13% of a core
in the app. The original app already skipped the method calls, but still
received the signals and polled timers. The collector keeps sampling system
history. `tools/measure.py --pages hidden --tick 250 --seconds 8` checks for
no collector calls during measurement and a process query after remapping.
The app's separate activation connection stays up.

### Filesystem usage only on Disks

A private bus trace at 250 ms showed seven `Filesystems` calls in seven
Overview ticks, now zero. On Disks both builds made eight calls (entry plus
seven ticks). Disk and interface graphs still get the same samples on every
page. In five batches of 40 calls against an idle release collector on a
private bus, the median collector work per `Filesystems` call was 80 µs of
CPU and nine reads. This avoids parsing mountinfo and asking each filesystem
for its capacity while those values aren't displayed.

### Processes table

The table owns the received list and indexes it by PID. To isolate allocations, count
allocator calls and requested bytes during transfer to the table and
`ProcessTable::set_processes` in an optimized build. Exclude construction of
the input and include tree layout. For 1,000 rows (PIDs 1 through 1,000,
parent set to `pid / 8`, names `worker{pid}`, app `editor` on even PIDs,
CPU `(pid * 13) % 50`), the median of 41 refreshes went from 3,275 allocations
and 517,086 bytes to 274 and 192,692 bytes. The resident memory figures below
include the rest of the app and collector.

### Reading and rendering checks

Run old and new collectors side by side on separate private buses. At each
of 250, 500, 1,000, 2,000 and 5,000 ms, both reported the same tick, sequence
number, 40 summary keys, hardware totals and device metadata. Every field
of a shared idle process matched. Live samples were taken independently.
Across those five pairs, total CPU differed by about 0.07 percentage points at most
and used memory by at most 47 MiB. In the 1 s pair, 966 of 969 common PIDs
were within 0.1 percentage points of one another on CPU.

The old and new screenshot examples with the same synthetic readings produced
byte-identical PNGs for all nine pages, a pinned Overview (`--pin 24`) and
the process list without an inspector (`--list`), all at 1280×960 and 2×.

### Alternating release builds at 1 Hz

Save both binaries from `1d55214` in `target/before` and put the new release
build in `target/release`. To reproduce the comparison, run

```sh
nice -n 19 tools/measure.py --bin target/before target/release \
    --pages overview processes --seconds 15 --runs 3
```

Medians of three runs per build and page, on a busy machine with other
builds running. CPU includes the app and collector. Startup always ends
at the first live Overview data, before any page switch.

| Page | Build | CPU (% of a core) | Peak RSS (MiB) | Steady RSS (MiB) | Voluntary switches/s | First data (ms) |
|---|---|---:|---:|---:|---:|---:|
| Overview | 0.6.0 | 5.19 | 269.15 | 269.00 | 273.10 | 750 |
| Overview | Updated | 4.88 | 268.41 | 268.20 | 269.78 | 442 |
| Processes | 0.6.0 | 4.91 | 277.06 | 276.96 | 274.86 | 420 |
| Processes | Updated | 4.90 | 275.44 | 275.33 | 271.34 | 479 |

CPU ranges overlapped on both pages. Overview went from 4.92–5.20% to
4.39–5.04% and Processes from 4.35–5.51% to 4.05–5.43%. The Processes CPU
median was effectively unchanged. Peak and steady RSS were lower in every
pair. Across all six starts per build, median first data was 576 ms before
and 473 ms after. Scheduling variation was large enough that these runs
cannot establish a startup speedup.

## 0.7.0 (2026-12-19)

### Process list and sampler checks

The process list now updates its order and values together on each sample, including
when the pointer is over it. The earlier measurements with the pointer off the table
still describe live updates. Pause holds the displayed list while the inspector
continues to receive fresh details.

On a private session bus, start the collector at a 5 s interval, request 250 ms
with `SetTick` and record the first three sample times from the change. With 0.6.3,
the three samples arrived after 5.03, 10.08 and 10.27 s. Waking the sampler when
the interval changes brought them to 0.27, 0.53 and 0.78 s in a repeat run.
These are individual runs, subject to scheduling jitter.

With process scanning active, a new CPU workload writing 1 MiB between samples
previously showed zero CPU and disk activity on its first appearance. It now
reported 0.51% CPU and 543,631 B/s in the test. The first scan after an idle
period still establishes a baseline for existing processes. A missed I/O read
also resets the baseline so the next interval can't inherit earlier activity.
