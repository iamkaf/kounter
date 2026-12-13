#!/bin/sh
# Install Kounter: from a release archive, or from a checkout after
# `cargo build --release --locked`.
#
#   packaging/install.sh                  # into ~/.local, for you alone
#   sudo packaging/install.sh --system    # into /usr/local
#   PREFIX=/usr DESTDIR=… packaging/install.sh --system   # what the RPM does
#   packaging/install.sh --uninstall      # (or --system --uninstall) remove it again
#   KOUNTER_BIN=~/.cargo/bin packaging/install.sh   # binaries from `cargo install`
#
# Nothing new is started or enabled; see the README for that. Installing over a running
# collector restarts it on the new binary, and --uninstall stops and disables it.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
# Where the binaries are: KOUNTER_BIN, a release archive's bin/, or cargo's output.
if [ -n "${KOUNTER_BIN:-}" ]; then
    target=$KOUNTER_BIN
elif [ -x "$root/bin/kounter" ]; then
    target=$root/bin
else
    target=${CARGO_TARGET_DIR:-$root/target}/release
fi

system=false
uninstall=false
for arg in "$@"; do
    case $arg in
        --system) system=true ;;
        --uninstall) uninstall=true ;;
        *) echo "usage: $0 [--system] [--uninstall]" >&2; exit 2 ;;
    esac
done

if $system; then
    prefix=${PREFIX:-/usr/local}
    units=$prefix/lib/systemd/user
else
    prefix=${PREFIX:-$HOME/.local}
    # systemd and D-Bus look under $XDG_DATA_HOME (~/.local/share) for user units and services.
    units=$prefix/share/systemd/user
fi
dest=${DESTDIR:-}
bindir=$prefix/bin
share=$prefix/share
id=io.github.iamkaf.Kounter
plasmoid=$share/plasma/plasmoids/io.github.iamkaf.kounter

files="$bindir/kounter $bindir/kounter-collector $bindir/kounter-tray
$units/kounter-collector.service
$share/dbus-1/services/$id.service
$share/applications/$id.desktop
$share/applications/$id.Tray.desktop
$share/icons/hicolor/scalable/apps/$id.svg"

# The user's own service manager, when this installs for the user running it (not into a
# DESTDIR, as a package build does, and not system-wide, where every user has their own).
user_systemd() {
    [ -z "$dest" ] && ! $system && command -v systemctl > /dev/null \
        && systemctl --user show-environment > /dev/null 2>&1
}

if $uninstall; then
    if user_systemd; then
        systemctl --user disable --now kounter-collector.service 2> /dev/null || :
    fi
    for f in $files; do rm -f "$dest$f"; done
    rm -rf "$dest$plasmoid"
    if user_systemd; then
        systemctl --user daemon-reload || :
    fi
    echo "Removed Kounter from $prefix."
    exit 0
fi

for bin in kounter kounter-collector kounter-tray; do
    if [ ! -x "$target/$bin" ]; then
        echo "$target/$bin is missing: build with cargo build --release --locked, or set KOUNTER_BIN." >&2
        exit 1
    fi
done

install -Dm755 -t "$dest$bindir" "$target/kounter" "$target/kounter-collector" "$target/kounter-tray"
# The unit and the D-Bus service name the collector by its installed path.
for f in kounter-collector.service:"$units" "$id.service":"$share/dbus-1/services"; do
    name=${f%%:*}
    dir=${f#*:}
    mkdir -p "$dest$dir"
    sed "s|@bindir@|$bindir|g" "$here/$name" > "$dest$dir/$name"
    chmod 644 "$dest$dir/$name"
done
install -Dm644 -t "$dest$share/applications" "$here/$id.desktop" "$here/$id.Tray.desktop"
install -Dm644 -t "$dest$share/icons/hicolor/scalable/apps" "$here/$id.svg"
rm -rf "$dest$plasmoid"
mkdir -p "$dest$plasmoid"
cp -r "$root/plasmoid/." "$dest$plasmoid/"
find "$dest$plasmoid" -type d -exec chmod 755 {} + -o -type f -exec chmod 644 {} +

if user_systemd; then
    systemctl --user daemon-reload || :
    # A collector already running keeps the old binary until restarted.
    systemctl --user try-restart kounter-collector.service || :
fi
echo "Installed Kounter into $prefix."
