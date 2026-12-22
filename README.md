# Kounter

![Kounter](.github/banner.png)

<p align="center">
  <a href="https://github.com/iamkaf/kounter/actions/workflows/ci.yml"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/iamkaf/kounter/ci.svg?variant=outline&amp;size=sm&amp;font=geist&amp;animate=glow&amp;mode=dark"><img alt="CI status" src="https://shieldcn.dev/github/iamkaf/kounter/ci.svg?variant=outline&amp;size=sm&amp;font=geist&amp;animate=glow&amp;mode=light"></picture></a>
  <a href="https://github.com/iamkaf/kounter/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/release/iamkaf/kounter.svg?variant=outline&amp;size=sm&amp;font=geist&amp;mode=dark"><img alt="Latest release" src="https://shieldcn.dev/github/release/iamkaf/kounter.svg?variant=outline&amp;size=sm&amp;font=geist&amp;mode=light"></picture></a>
  <a href="#license"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/license-MIT%20or%20Apache--2.0-71717A.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;mode=dark"><img alt="MIT or Apache 2.0 license" src="https://shieldcn.dev/badge/license-MIT%20or%20Apache--2.0-71717A.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;mode=light"></picture></a>
  <a href="https://kde.org/plasma-desktop/"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/KDE%20Plasma-6-1D99F3.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=kde&amp;mode=dark"><img alt="KDE Plasma 6" src="https://shieldcn.dev/badge/KDE%20Plasma-6-1D99F3.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=kde&amp;mode=light"></picture></a>
  <a href="https://www.rust-lang.org/"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/Rust-1.100-CE422B.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=rust&amp;mode=dark"><img alt="Rust 1.100" src="https://shieldcn.dev/badge/Rust-1.100-CE422B.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=rust&amp;mode=light"></picture></a>
</p>

A system monitor for KDE Plasma 6 on Wayland: CPU, memory, GPU, disks, network, sensors and
every process, in an app, in panel widgets and in the tray. It stays responsive however many processes you
run, and costs next to nothing while it watches.

![The Overview](.github/screenshots/overview.png)

## Why Kounter

Plasma's System Monitor freezes on its Processes page when a lot of processes are running.
Kounter doesn't.

We ran both side by side on their Processes screens, started thousands of idle processes,
then ended them all at once:

| Processes | System Monitor's longest freeze | Time it was frozen | Kounter's UI thread, busiest second |
|---|---|---|---|
| 660 (a normal desktop) | 0.07 s | none | 1% of a core |
| 2,660 | 0.3 s | 2 s of 30 | 1% |
| 5,660 | 0.6 s | 5 s of 30 | 1% |
| 10,660 | 1.0 s | 7 s of 30 | 1% |
| 10,000 exit at once | **6.8 s** | 6.8 s of 15 | 1% |

System Monitor does its process bookkeeping on the thread that draws its window, which hit
78% of a core at 10,660 processes and 100% while they exited. Kounter reads processes in a
separate collector process (10% of a core at 10,660), and the app only draws what it's sent.

It's also cheap. At the default one-second rate, with about 620 processes:

| | CPU (one core) | Memory |
|---|---|---|
| Kounter: collector, panel widgets only | 0.07% | 30 MB |
| Kounter: collector and app, window open | 1.3% | 230 MB |
| Mission Center, window open | 11.1% | 480 MB |

The collector's memory is mostly NVIDIA's library; without an NVIDIA card it's about 5 MB.
Measured on a Ryzen 9 7900X with an RTX 4070 Ti Super and Plasma 6.8.
[docs/perf.md](docs/perf.md) has every measurement and how it was taken.

## Features

- **Overview** compares CPU and GPU load, memory, disk and network activity over the
  same minute, five minutes or hour. Move across a graph to compare readings at the
  same instant. Click a metric name to open its page.
- **Investigate a spike** by clicking the graph. While Overview is open, Kounter
  remembers up to one minute of the selected process ranking in memory. Pinned
  rankings are read-only. For older samples, the panel compares readings then and
  now. Click the same point again or press Escape to resume.
- **Top processes** ranks by CPU, memory, GPU or disk. Select a live row to inspect
  it alongside the graphs. **All processes** opens the full list sorted by that metric.
  In narrow windows, open **Top processes** from the bottom of the window.
- **Hardware** opens a menu of detailed views.
  - **CPU** shows load, clock, temperature, load average and a graph per thread.
  - **Memory:** what's used, cached and free, and swap.
  - **GPU:** load, video memory, temperature, power and clock.
  - **Disks:** each drive's reads, writes and how busy it is, and how full each
    filesystem is.
  - **Network:** each interface's traffic, totals and addresses.
  - **Sensors** groups readings by chip. Filter by temperature, fan speed, power,
    voltage or current to compare devices.

  Move across any graph to read it at that instant.
- **Processes** starts in **Flat** view, with the busiest process first. **Tree** sorts
  siblings by their own readings. **Apps** groups desktop applications and sorts them
  by their totals. Switch views directly in the toolbar or use the view menu in a narrow
  window. Kounter remembers your last choice.
  - Click a heading to sort and again to reverse. The active resource column shows bars
    relative to the largest reading in the list. CPU percentages are shares of the whole
    machine. A dash means the reading is unavailable.
  - The list stays sorted under the pointer. Press **Space** or click **Pause** to hold
    the rows and their readings still. Process details stay live. Press **Space** again,
    change the search or leave the page to resume.
  - Search by name, command line or PID. **Enter** opens the first result. **Escape**
    clears a focused search. The **Mine** and **Uses GPU** filters work together.
  - Select a process to see its details, set priority, suspend it or end it. Kounter
    asks before suspending or ending a process. You can force quit one that ignores
    **End**. Press **Escape** to return to the list.
- **Panel widgets you can read from across the room:** one per metric, all solid bars, in
  the color you choose. Click one for a minute of history and the busiest processes.
- **Tray icons:** for desktops without Plasma's panel.
- **NVIDIA GPUs:** load, video memory, encoder, temperature, power, clock, fan, and each
  process's share of the card.
- **Settings:** an update rate from 250 ms to 5 s, and Kounter's blue or Plasma's accent color.
  Kounter opens at the size, page and process sort you left it at.

![The Processes screen](.github/screenshots/processes.png)

![The CPU page](.github/screenshots/cpu.png)

![The Disks page](.github/screenshots/disks.png)

### The panel widgets

![The panel widgets: a bar per CPU thread and its temperature, memory and swap, GPU load and VRAM, network down and up](.github/widgets.png)

The narrow bar beside the CPU's is its temperature, from 0 to 100 °C. The GPU's load counts
its video encoder, so recording and streaming show. The network bar is on a log scale from 1 KiB/s to the fastest your connection has gone, so a trickle still shows
and a full bar is your best. Each widget stays in its own color and turns red only past a
threshold: CPU or memory over 90%, or the GPU over 85 °C.

Sizes and rates are in binary units everywhere: KiB, MiB/s, GiB.

## Install

### Fedora

Download the RPM from [Releases](https://github.com/iamkaf/kounter/releases), then:

```sh
sudo dnf install ./kounter-*.fc44.x86_64.rpm
```

### Other distributions

The release archive has the binaries and an install script that puts everything in
`~/.local`. The binaries are the RPM's, built on Ubuntu 24.04, so they need glibc 2.39 or
newer: Debian 13, Ubuntu 24.04 and anything since. Besides Plasma 6, they use `libxcb`,
`libxkbcommon`, `libxkbcommon-x11`, the Vulkan loader and fontconfig, which a desktop
usually has.

```sh
tar xf kounter-*-x86_64-linux.tar.gz
cd kounter-*-x86_64-linux
packaging/install.sh
```

Run it again from a newer archive to upgrade: it restarts a running collector on the new
binary. `--uninstall` stops the collector and removes everything; `--system` installs into
`/usr/local` (run it with `sudo`).

### From source

You need Rust 1.100 or newer. On Fedora:

```sh
sudo dnf install gcc libxcb-devel libxkbcommon-x11-devel wayland-devel fontconfig-devel freetype-devel
git clone https://github.com/iamkaf/kounter
cd kounter
cargo build --release --locked
packaging/install.sh
```

After a `cargo install`, run `KOUNTER_BIN=~/.cargo/bin packaging/install.sh` from a checkout
to add the service, the desktop entries and the panel widget.

## Use

- **The app:** open Kounter from the launcher.
- **History from login:** the collector starts by itself when something first asks for it.
  To keep history from the moment you log in, run
  `systemctl --user enable --now kounter-collector`.
- **Panel widgets:** right-click the panel, choose **Add Widgets…** and add **Kounter**,
  once per metric. Right-click one and choose **Configure** to pick its metric, its color
  (Kounter's, Plasma's accent or your own) and its bars: per thread, per core or one for the
  CPU, and whether to show the second bar: CPU temperature, swap, video memory or upload.
- **Tray icons:** start **Kounter Tray Icons** from the launcher.
  `kounter-tray --only cpu,gpu` shows fewer icons.
- Press `/` or `Ctrl+F` to find a process, or `Ctrl+1` through `Ctrl+8` to switch pages.
  On Overview and Processes, `Space` pauses or resumes the graphs or list.
  In process details, `Delete` asks
  to end the selected process, `Enter` confirms and `Escape` backs out.

Settings are in `~/.config/kounter/`. The fastest your network has gone is in
`~/.local/state/kounter/`.

## How it works

```
 kounter (app)    panel widgets (QML)    kounter-tray
        \                 |                  /
         `---- session bus: io.github.iamkaf.Kounter ----'
                          |
                  kounter-collector        systemd user service
              /proc · /sys · NVML          the only part that reads the system
```

The collector samples on a timer and keeps an hour of history. It reads processes only while
something is showing them. The app stops asking while it's minimized.

GPU readings currently require an NVIDIA GPU. Kounter runs without root. What is still
missing is in [docs/roadmap.md](docs/roadmap.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report suspected vulnerabilities through the
[security policy](./SECURITY.md), not a public issue.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
