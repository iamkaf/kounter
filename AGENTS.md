# Working on this repo

Read `BRIEF.md` first. It is the spec: architecture, data sources, budgets, design tokens and milestones. The mockups are in `design/` (start with `design/screenshots/`; open `design/html/*.html` for exact CSS values). Numbers in the mockups are sample data.

## Rules

- Work milestone by milestone (BRIEF.md §8). Finish and check a milestone before starting the next.
- Before writing GPUI code, check the current state of GPUI (crates.io release vs git) as BRIEF.md §4 describes. Pin git dependencies by `rev` and commit `Cargo.lock`. Don't bump the GPUI revision without asking.
- The collector is the only component that reads `/proc`, `/sys` or NVML. The app and the widgets get everything over D-Bus.
- No `unwrap()`/`expect()` on runtime data in the collector: processes vanish mid-read all the time. Treat a missing `/proc/[pid]` file as "process exited".
- Parsers get unit tests against fixture files copied from a real `/proc` (put them under `crates/collector/tests/fixtures/`).
- Keep `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` clean.
- Measure before optimizing; record results in `docs/perf.md`.
- The plasmoid stays pure QML (no compiled plugin).
- Ask before anything that needs root, polkit, or changes system configuration.

## Useful commands

- `cargo run -p kounter-collector -- --dump`: take two samples and print everything the collector read.
- `cargo run --release -p kounter-collector -- --measure 30`: the collector's own CPU use, without and with process scanning. Record results in `docs/perf.md`.
- `cargo bench -p kounter-collector`: parser benchmarks on the fixtures, plus timings of live `/proc` reads.
- Poke a running collector: `busctl --user call io.github.iamkaf.Kounter /io/github/iamkaf/Kounter io.github.iamkaf.Kounter Summary` (or `History su cpu 60`, `Processes ssu cpu "" 10`, …).
- Processes are scanned only while a client calls `Processes()` (at least every 10 s); see `docs/perf.md` for why.
- `cargo run --release -p kounter`: the app (needs a collector on the session bus). With `KOUNTER_TIMING=1` it prints its startup steps and the window's decorations on stderr.
- `cargo run -p kounter --features test-support --example screenshot -- out.png`: render the window off screen to a PNG with made-up readings (`--live` uses the running collector, `--processes` shows the Processes screen). No window opens on the desktop.
- `cargo test -p kounter --features test-support`: also runs `tests/ui.rs`, which drives the view with synthetic keys and clicks.
- `cargo clippy --all-targets --features kounter/test-support -- -D warnings` lints the example and UI tests too.
- `tools/window-test.py` (after `cargo build --release`): opens the real window on KDE Plasma and drives it through KWin scripts and the RemoteDesktop portal: dragging, resizing, the window buttons, no D-Bus calls while minimized, and ending a process from the Processes screen (`--measure` adds a CPU measurement). It takes over the pointer for about a minute, so ask before running it. The first run shows KDE's remote-control prompt; the approval is remembered in `target/window-test/`.
