# Kounter

![Kounter](.github/banner.png)

<p align="center">
  <a href="https://github.com/iamkaf/kounter/actions/workflows/ci.yml"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/iamkaf/kounter/ci.svg?variant=outline&amp;size=sm&amp;font=geist&amp;animate=glow&amp;mode=dark"><img alt="CI status" src="https://shieldcn.dev/github/iamkaf/kounter/ci.svg?variant=outline&amp;size=sm&amp;font=geist&amp;animate=glow&amp;mode=light"></picture></a>
  <a href="https://github.com/iamkaf/kounter/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/github/release/iamkaf/kounter.svg?variant=outline&amp;size=sm&amp;font=geist&amp;mode=dark"><img alt="Latest release" src="https://shieldcn.dev/github/release/iamkaf/kounter.svg?variant=outline&amp;size=sm&amp;font=geist&amp;mode=light"></picture></a>
  <a href="#license"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/license-MIT%20or%20Apache--2.0-71717A.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;mode=dark"><img alt="MIT or Apache 2.0 license" src="https://shieldcn.dev/badge/license-MIT%20or%20Apache--2.0-71717A.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;mode=light"></picture></a>
  <a href="https://kde.org/plasma-desktop/"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/KDE%20Plasma-6-1D99F3.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=kde&amp;mode=dark"><img alt="KDE Plasma 6" src="https://shieldcn.dev/badge/KDE%20Plasma-6-1D99F3.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=kde&amp;mode=light"></picture></a>
  <a href="https://www.rust-lang.org/"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/Rust-1.100-CE422B.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=rust&amp;mode=dark"><img alt="Rust 1.100" src="https://shieldcn.dev/badge/Rust-1.100-CE422B.svg?variant=secondary&amp;size=sm&amp;font=geist&amp;logo=rust&amp;mode=light"></picture></a>
</p>

A system monitor for KDE Plasma 6 on Wayland: CPU, memory, GPU, network and every process,
in a desktop app, in panel widgets and in the tray. It is built to cost next to nothing
while it watches.

![The Overview](.github/screenshots/overview.png)

## What's in it

- **One collector for everything.** `kounter-collector` runs as a systemd user service,
  samples the system once a second and keeps an hour of history. The app, the panel widgets
  and the tray all ask it over D-Bus, so the system is read once however many views are open.
- **The app.** An overview with live graphs, a per-thread heat grid and a GPU card, and a
  Processes screen with tree, flat and apps views, filters, a details pane, and suspend,
  priority and end-process actions. Built with [GPUI](https://www.gpui.rs/).
- **Panel widgets you can read from across the room.** One widget per metric, all solid
  bars the panel's full height: one per CPU thread; memory with a thin swap bar beside it;
  GPU load (counting the video encoder) beside video memory; download beside upload, where
  full is the fastest your connection has gone. Each stays in its own color and turns red
  only past a threshold. Click one for a minute of history, the per-thread grid and the
  busiest processes. Pure QML.
- **Tray icons.** `kounter-tray` puts CPU, memory and GPU load in the system tray, for
  desktops without Plasma's panel.
- **NVIDIA GPUs** through NVML: load, video memory, encoder, temperature, power, clock, fan,
  and each process's use of the card.
- **Settings.** An update rate from 250 ms to 5 s, and an accent color: Kounter's blue, or
  Plasma's accent, followed as you change it.

![The Processes screen](.github/screenshots/processes.png)

## What it costs

Measured on a Ryzen 9 7900X with an RTX 4070 Ti Super and about 620 processes, at the
default one-second rate:

| | CPU (one core) | Memory |
|---|---|---|
| Collector, panel widgets only | 0.07% | 30 MB |
| Collector and app, window open | 1.3% | 230 MB |
| Mission Center, window open | 11.1% | 480 MB |

The collector's memory is mostly NVIDIA's library; without an NVIDIA card it stays at about
5 MB. [docs/perf.md](docs/perf.md) has every measurement and how it was taken.

## Install

### Fedora

Download the RPM from [Releases](https://github.com/iamkaf/kounter/releases) and install it:

```sh
sudo dnf install ./kounter-*.fc44.x86_64.rpm
```

### Other distributions

The release archive (`kounter-<version>-x86_64-linux.tar.gz`) has the binaries, built on
Fedora 44, and an install script that puts everything in `~/.local`:

```sh
tar xf kounter-*-x86_64-linux.tar.gz
cd kounter-*-x86_64-linux
packaging/install.sh
systemctl --user daemon-reload
```

`packaging/install.sh --uninstall` removes it again; `--system` installs into `/usr/local`
instead (run it with `sudo`).

### From source

You need Rust 1.100 or newer and a few libraries. On Fedora:

```sh
sudo dnf install gcc libxcb-devel libxkbcommon-x11-devel wayland-devel fontconfig-devel freetype-devel
git clone https://github.com/iamkaf/kounter
cd kounter
cargo build --release --locked
packaging/install.sh
systemctl --user daemon-reload
```

If you prefer `cargo install --locked --git https://github.com/iamkaf/kounter kounter kounter-collector kounter-tray`,
run `KOUNTER_BIN=~/.cargo/bin packaging/install.sh` from a checkout afterwards: it adds the
service, the D-Bus activation file, the desktop entries and the panel widget.

## Use it

- **The app:** open Kounter from the launcher. The collector starts by itself the first time
  anything asks for it. To keep history from the moment you log in, enable it:

  ```sh
  systemctl --user enable --now kounter-collector
  ```

- **Panel widgets:** right-click the panel, choose **Add Widgets…** and add **Kounter**.
  Right-click a widget and choose **Configure** to pick its metric. Add one per metric you
  want to see.
- **Tray icons:** start **Kounter Tray Icons** from the launcher, or add it in System
  Settings → Autostart. `kounter-tray --only cpu,gpu` shows fewer icons.
- **Keys:** `/` focuses the process filter. On the Processes screen, `Delete` asks to end
  the selected process and `Enter` confirms; `Escape` backs out.

Settings live in `~/.config/kounter/`. What the collector learns, the fastest your network
has gone, is kept in `~/.local/state/kounter/`.

## How it works

```
 kounter (app)    panel widgets (QML)    kounter-tray
        \                 |                  /
         `---- session bus: io.github.iamkaf.Kounter ----'
                          |
                  kounter-collector        systemd user service
              /proc · /sys · NVML          the only part that reads the system
```

The collector samples on a timer, keeps ring buffers of history, and scans processes only
while someone looks at them. The app draws what it's sent and stops asking while it's
minimized.

Not there yet: AMD and Intel GPUs (the collector is ready for them), the dedicated CPU,
memory, GPU, disk, network and sensor pages the sidebar lists, and anything that needs root.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Use the repository's [security policy](./SECURITY.md)
instead of a public issue for suspected vulnerabilities.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
