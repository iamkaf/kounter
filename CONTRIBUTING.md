# Contributing to Kounter

Thanks for helping. Kounter is small on purpose: a system monitor for KDE Plasma 6 that costs
next to nothing while it runs. Changes that keep it that way are welcome.

## What fits

- Bug fixes, especially wrong readings: include what Kounter showed and what the system
  says (`/proc`, `nvidia-smi`, another monitor).
- AMD and Intel GPU support behind the collector's `Gpu` trait (`crates/collector/src/gpu.rs`).
- Packaging for other distributions.

## What doesn't

- Anything that reads `/proc`, `/sys` or NVML outside the collector. The app, the panel widget
  and the tray get everything over D-Bus.
- Anything that needs root or polkit, such as managing other users' processes.
- A compiled plugin for the panel widget: it stays pure QML.
- Work that makes the collector or the app measurably more expensive without a reason. Check
  the numbers in [docs/perf.md](docs/perf.md) before and after.

## Setup

You need Rust 1.100 or newer. On Fedora:

```sh
sudo dnf install gcc libxcb-devel libxkbcommon-x11-devel wayland-devel fontconfig-devel freetype-devel
cargo build
```

Run a collector in one terminal and the app in another:

```sh
cargo run --release -p kounter-collector
cargo run --release -p kounter
```

[AGENTS.md](AGENTS.md) lists the rest of the tools: `--dump` and `--measure` on the
collector, off-screen screenshots of the app, the panel widget preview, `qmllint`, and how
to try the widget inside Plasma without adding it to your panel. The design tokens are in
`crates/app/src/theme.rs`. The app uses official GPUI 0.3.0. Component, Base and Assets
share a pinned [GPUI Kit revision](https://github.com/longbridge/gpui-kit/commit/5e6fdb4bd721185b574735f66b1cba4386707f07)
because the published Kit 0.13.0 predates the [runtime migration](https://github.com/longbridge/gpui-kit/pull/4576).
Kit still names the default feature `gpui-pre` and uses `gpui-pre-macros` at build time.
Check `cargo tree -p kounter` for a single GPUI runtime when updating.

## Checks

CI runs these; run them before you open a pull request:

```sh
cargo fmt --check
cargo clippy --locked --all-targets --features kounter/test-support -- -D warnings
cargo test --locked --workspace --features kounter/test-support
```

For changes to the panel widget, also run
`qmllint -I /usr/lib64/qt6/qml plasmoid/contents/ui/*.qml` (the only expected warnings are
the ones AGENTS.md lists) and `tools/plasmoid-preview.py out.png` with a collector running.

`tools/window-test.py` drives the real window on KDE Plasma: dragging, resizing, the window
buttons and ending a process. It takes over your pointer for about a minute, so CI doesn't
run it; run it yourself for changes to the window or the title bar.

## Rules worth knowing

- In the collector, no `unwrap()` or `expect()` on runtime data: processes vanish mid-read.
  A missing `/proc/[pid]` file means the process exited.
- Parsers get unit tests against fixture files copied from a real `/proc`
  (`crates/collector/tests/fixtures/`).
- Measure before optimizing, and record the results in `docs/perf.md`.
- Don't bump the GPUI or gpui-component versions in a pull request about something else.

## Pull requests

Keep each one to one change. Say what it changes and how you checked it; for anything
visible, add a screenshot (`cargo run -p kounter --features test-support --example screenshot -- out.png`
renders one without opening a window). If it changes how much CPU or memory Kounter uses,
include the numbers.

For security problems, don't open an issue or a pull request: follow [SECURITY.md](SECURITY.md).
