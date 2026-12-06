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
