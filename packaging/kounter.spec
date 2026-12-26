# Kounter for Fedora. Cargo fetches the locked crates at build time, so a COPR build needs
# "Enable internet access during builds" turned on in the project's settings.
#
# Build locally from a checkout:
#   git archive --prefix=kounter-VERSION/ -o ~/rpmbuild/SOURCES/kounter-VERSION.tar.gz HEAD
#   rpmbuild -ba packaging/kounter.spec

# Cargo builds the binaries; there is no separate debug info package.
%global debug_package %{nil}
# Plasma caches compiled QML by file path and modification time. rpmbuild would set every
# file's time to the changelog date, so two releases on one day would look the same to that
# cache and an upgrade would keep running the old panel widget.
%global clamp_mtime_to_source_date_epoch 0
%if %{defined kounter_bin}
# Binaries passed in (see %%build) go in exactly as they are, already stripped.
%global __strip /bin/true
%endif

Name:           kounter
Version:        0.8.1
Release:        1%{?dist}
Summary:        A fast system monitor for KDE Plasma

License:        MIT OR Apache-2.0
URL:            https://github.com/iamkaf/kounter
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo
BuildRequires:  rust >= 1.100
BuildRequires:  gcc
BuildRequires:  pkgconfig(xcb)
BuildRequires:  pkgconfig(xkbcommon-x11)
BuildRequires:  pkgconfig(wayland-client)
BuildRequires:  pkgconfig(fontconfig)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  systemd-rpm-macros
BuildRequires:  desktop-file-utils

# Loaded at run time rather than linked.
Requires:       vulkan-loader
Requires:       fontconfig
Requires:       libwayland-client
# The panel widget is pure QML on Plasma's own modules.
Recommends:     plasma-workspace

%description
Kounter shows what your machine is doing: CPU, memory, GPU, network and every process.
A small collector samples the system once a second as a systemd user service and serves
the readings on the session bus; the desktop app, the Plasma panel widget and the tray
icons all read from it, so the system is read once however many views are open.

%prep
%autosetup -n %{name}-%{version}

%build
# The release workflow builds the binaries once, on an older glibc, and passes them in with
# --define "kounter_bin DIR", so the RPM and the archive for other distributions carry the
# same ones. Without it, build them here.
%if %{undefined kounter_bin}
export CARGO_HOME=%{_builddir}/cargo-home
cargo build --release --locked -p kounter -p kounter-collector -p kounter-tray
%endif

%install
%{?kounter_bin:KOUNTER_BIN=%{kounter_bin}} PREFIX=%{_prefix} DESTDIR=%{buildroot} sh packaging/install.sh --system
# install.sh puts user units under $PREFIX/lib; on Fedora that is %%{_userunitdir}.
if [ "%{_prefix}/lib/systemd/user" != "%{_userunitdir}" ]; then
    mkdir -p %{buildroot}%{_userunitdir}
    mv %{buildroot}%{_prefix}/lib/systemd/user/* %{buildroot}%{_userunitdir}/
fi

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/*.desktop

%post
%systemd_user_post kounter-collector.service

%preun
%systemd_user_preun kounter-collector.service

%postun
# Restart running collectors on the new binary after an upgrade.
%systemd_user_postun_with_restart kounter-collector.service

%files
%license LICENSE-MIT LICENSE-APACHE
%doc README.md
%{_bindir}/kounter
%{_bindir}/kounter-collector
%{_bindir}/kounter-tray
%{_userunitdir}/kounter-collector.service
%{_datadir}/dbus-1/services/io.github.iamkaf.Kounter.service
%{_datadir}/applications/io.github.iamkaf.Kounter.desktop
%{_datadir}/applications/io.github.iamkaf.Kounter.Tray.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.iamkaf.Kounter.svg
%{_datadir}/plasma/plasmoids/io.github.iamkaf.kounter/

%changelog
* Sat Dec 26 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.8.1-1
- Panel widget: the CPU temperature bar turns red only from 90 °C, not with the load.

* Tue Dec 22 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.8.0-1
- Panel widget: a narrow bar beside the CPU bars shows the temperature, 0 to 100 °C.

* Sat Dec 19 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.7.0-1
- Processes: live sorting under the pointer, an explicit pause, responsive columns,
  one-click views and keyboard search. Flat is the default for new configurations.
- Collector: apply rate changes promptly and count CPU and disk activity from new jobs.

* Sat Dec 12 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.6.3-1
- Keep graph peaks, run on older glibc, fix sensors and filesystem fullness, confirm suspend, escalate to force quit, and restart the collector on upgrade.

* Fri Dec 11 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.6.2-1
- Confirm actions against the same process, keep history and thread graphs whole across gaps, and show fresh disk usage.

* Fri Dec 11 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.6.1-1
- Use less CPU while paused or hidden, and start faster.

* Fri Dec 11 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.6.0-1
- Fit the monitor in a 560 by 500 window and simplify navigation.
- Compare past and current usage when process history is unavailable.
- Sort from the full column heading and use square title bar controls.

* Fri Dec 11 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.5.0-1
- Compare resources on a shared timeline and inspect recent process rankings.
- Add process search across tabs, inline process details, and sensor filters.
- Preserve short spikes when drawing long histories.

* Fri Dec 11 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.4.0-1
- Move the desktop app to official GPUI 0.3.0.
- Compare CPU and GPU histories on Overview, add disk activity, and let the
  process table fill the window when the details pane is closed.
- Fix stale process names, private memory, filtering and collector error reporting.

* Mon Dec 07 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.3.0-1
- App: CPU, Memory, GPU, Disks, Network and Sensors pages, each with its busiest
  processes. The sidebar is on every page, Processes included, with each page's reading,
  and shows icons only in narrow windows.
- App: a visual pass: graph axes line up with their lines, read and write (and down and
  up) are told apart, tabular figures, and nothing wraps or overflows at the smallest size.
- Collector: Disks(), Filesystems(), Interfaces() and Sensors() (hwmon and the NVIDIA
  card), disk read and write rates with history, free memory, load averages and uptime.

* Mon Dec 07 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.2.0-1
- Panel widget: choose each widget's color (Kounter's, Plasma's accent or your own) and
  its bars: CPU per thread, per core or one bar; the second bar beside memory, GPU and
  network on or off; whether the GPU bar counts the video encoder.
- Collector: PerCoreLoad(), each physical core's load.
- Panel widget: bars fill in whole pixels, so they all stand on one line.
- RPM: keep the files' modification times, so Plasma doesn't keep running a cached older
  panel widget after an upgrade.

* Mon Dec 07 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.1.1-1
- Panel widget: redrawn to be read from across the room, all solid bars: one per CPU
  thread, memory and swap, GPU load and video memory, download and upload. Red only past
  a threshold.
- Panel widget: the GPU bar counts the video encoder, so recording and streaming show.
- Network bars: full is the fastest the collector has seen on this machine, remembered
  across restarts (Summary keys net_peak_down and net_peak_up), not a fixed scale.
- Panel widget: keep a fixed width as the numbers change, so it doesn't shift the panel.

* Mon Dec 07 2026 Kaf <53307144+iamkaf@users.noreply.github.com> - 0.1.0-1
- First release.
