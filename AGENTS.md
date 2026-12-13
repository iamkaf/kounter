# Working on this repo

README.md describes the architecture; `docs/perf.md` has the performance budgets and every measurement; the design tokens are in `crates/app/src/theme.rs`.

## Rules

- Use the official GPUI and gpui_platform releases supported by the pinned GPUI Kit revision. Bump them together, and only after asking. Commit `Cargo.lock`.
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
- `cargo run -p kounter --features test-support --example screenshot -- out.png`: render the window off screen to a PNG with made-up readings (`--live` uses the running collector, `--page <overview|processes|cpu|memory|gpu|disks|network|sensors|settings>` picks the page, `--size WxH` the window's size in logical pixels (default 1280x960; the minimum is 560x500, with Top processes below the graphs), `--pin N` selects a sample N ticks ago on Overview, `--list` leaves the process table unselected, `--threads N` makes up a CPU with N threads, and `--accent RRGGBB` draws with another accent). No window opens on the desktop. The README's screenshots are these at the default size, scaled to 1600x1200.
- `cargo test -p kounter --features test-support`: also runs `tests/ui.rs`, which drives the view with synthetic keys and clicks.
- `cargo clippy --all-targets --features kounter/test-support -- -D warnings` lints the example and UI tests too.
- `cargo run --release -p kounter-tray` (`-- --only cpu,gpu`): the tray icons, one StatusNotifierItem per metric. `KOUNTER_ICON_DUMP=dir cargo test -p kounter-tray dump` writes the icons as raw ARGB files.
- Settings: the update rate is the collector's (`SetTick`, kept in `~/.config/kounter/collector.conf`); the accent is the app's (`~/.config/kounter/app.conf`), and "Plasma accent" follows `~/.config/kdeglobals`. When testing, point `XDG_CONFIG_HOME` at a scratch directory so the real settings stay as they are.
- `packaging/install.sh` installs a release build into `~/.local` (`--system` for `/usr/local`, `--uninstall` to remove); `packaging/kounter.spec` builds the RPM with it. To try D-Bus activation without touching the session, install with `PREFIX=<scratch> packaging/install.sh --system` and call the collector inside `XDG_DATA_DIRS=<scratch>/share dbus-run-session -- …`.
- `tools/window-test.py` (after `cargo build --release`): opens the real window on KDE Plasma and drives it through KWin scripts and the RemoteDesktop portal: dragging, resizing, the window buttons, no D-Bus calls while minimized, and ending a process from the Processes screen (`--measure` adds a CPU measurement). It takes over the pointer for about a minute, so ask before running it. The first run shows KDE's remote-control prompt; the approval is remembered in `target/window-test/`.
- `tools/freeze-test.py`: Plasma's System Monitor and the installed Kounter side by side on their Processes screens while 10,000 idle processes start and exit; prints the table in `docs/perf.md`. It restarts System Monitor, clicks through the same portal, and takes about three minutes, so ask before running it.
- `tools/plasmoid-preview.py out.png` (with a collector running): renders the panel widget offscreen with the stock `qml` runtime: every metric at 28, 36 and 48 px, on a vertical panel, and two popups. No plasma-sdk needed, no window opens. Keep anything that needs Plasma's `Plasmoid` object in `main.qml` so this keeps working.
- `tools/banners.py`: redraws `.github/banner.png` and `.github/widgets.png` from the widget's own QML with made-up readings (offscreen, no collector needed). Run it after changing how the widgets look.
- `/usr/lib64/qt6/bin/qmllint -I /usr/lib64/qt6/qml plasmoid/contents/ui/*.qml`: lint the widget. The only expected warnings are "Unqualified access" for `i18n` and the settings page's `cfg_` properties, which Plasma provides at run time.
- Try the widget inside Plasma without touching the panel: `kpackagetool6 -t Plasma/Applet -i plasmoid` (or `-u` to update), `plasmawindowed io.github.iamkaf.kounter`, then `kpackagetool6 -t Plasma/Applet -r io.github.iamkaf.kounter`. Don't add it to the real panel without asking.
