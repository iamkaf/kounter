#!/usr/bin/python3 -I
"""Measure the release app and collector on a private X server and session bus.

cargo build --release --locked
tools/measure.py [--seconds 30] [--runs 3] [--bin target/before target/release]

Needs Linux, Xvfb, libXtst, dbus-daemon and dbus-monitor. Never sends input to
the desktop. Startup is from app launch to first live data on Overview, with a
ready collector. CPU and switches exclude startup and warm-up (longer for hidden windows).
"""
import argparse
from contextlib import contextmanager
import ctypes as c
import os
from pathlib import Path
import re
import select
import signal
from statistics import median
import subprocess as sp
import tempfile
import time

PAGES = {"overview": 1, "processes": 2, "cpu": 3}


@contextmanager
def start(*args, **kwargs):
    with sp.Popen(args, **kwargs) as child:
        try:
            yield child
        finally:
            child.terminate()
            try:
                child.wait(timeout=3)
            except sp.TimeoutExpired:
                child.kill()


def ready(child):
    if select.select([child.stdout], [], [], 10)[0]:
        line = child.stdout.readline().decode().strip()
        if line:
            return line
    raise RuntimeError(f"{child.args[0]} did not start")


def wait_for(child, log, pattern):
    deadline = time.monotonic() + 15
    while True:
        data = os.pread(log.fileno(), 65536, 0)
        match = re.search(pattern, data)
        if match:
            return match
        if child.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError(f"Missing {pattern!r} from {child.args[0]}: {data.decode(errors='replace')}")
        time.sleep(.01)


def select_page(display, page, restore=None):
    # Xvfb starts with the pointer over the centered window. Send Ctrl+N,
    # then move the pointer off the window so the process order isn't held.
    x11 = c.CDLL("libX11.so.6")
    xtest = c.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = c.c_void_p
    d = c.c_void_p(x11.XOpenDisplay(display.encode()))
    if not d:
        raise RuntimeError("Cannot open private X server")
    try:
        if page == "hidden":
            if restore:
                x11.XMapWindow(d, restore)
            else:
                root = x11.XDefaultRootWindow(d)
                window, root_out, unused = c.c_ulong(), c.c_ulong(), c.c_int()
                x11.XQueryPointer(d, root, c.byref(root_out), c.byref(window),
                                  *(c.byref(unused) for _ in range(5)))
                if not window.value:
                    raise RuntimeError("No window under the pointer on Xvfb")
                x11.XUnmapWindow(d, window)
                return window
        elif page == "paused":
            for down in (1, 0):
                xtest.XTestFakeKeyEvent(d, x11.XKeysymToKeycode(d, 32), down, 0)
        elif page != "overview":
            ctrl, key = 0xffe3, ord(str(PAGES[page]))
            for sym, down in [(ctrl, 1), (key, 1), (key, 0), (ctrl, 0)]:
                xtest.XTestFakeKeyEvent(d, x11.XKeysymToKeycode(d, sym), down, 0)
        xtest.XTestFakeMotionEvent(d, 0, 5, 5, 0)
        x11.XSync(d, 0)
    finally:
        x11.XCloseDisplay(d)


def tree(pid):
    yield pid
    for file in Path(f"/proc/{pid}/task").glob("*/children"):
        try:
            for child in file.read_text().split():
                yield from tree(int(child))
        except (FileNotFoundError, ProcessLookupError):
            pass


def counters(pid):
    # Linux MAKE_PROCESS_CPUCLOCK(pid, CPUCLOCK_SCHED) counts all threads,
    # including those that exited. /proc/PID/stat only has 10 ms resolution here.
    cpu = time.clock_gettime_ns((~pid << 3) | 2)
    switches = 0
    for status in Path(f"/proc/{pid}/task").glob("*/status"):
        try:
            switches += int(status.read_bytes().split(b"voluntary_ctxt_switches:")[1].split()[0])
        except (FileNotFoundError, ProcessLookupError):
            pass
    return cpu, switches


def measure(app, collector, seconds):
    totals = [0, 0]
    switches = 0
    memory = []
    previous = {}
    page_size = os.sysconf("SC_PAGE_SIZE")
    start_time = time.monotonic()
    for i in range(seconds * 4 + 1):
        time.sleep(max(0, start_time + i / 4 - time.monotonic()))
        rss = 0
        for index, root in enumerate((app, collector)):
            if root.poll() is not None:
                raise RuntimeError(f"{root.args[0]} exited during measurement")
            for pid in tree(root.pid):
                try:
                    pages = Path(f"/proc/{pid}/statm").read_text().split()[1]
                    rss += int(pages) * page_size
                    if i % 4:
                        continue
                    cpu, vcsw = counters(pid)
                except (FileNotFoundError, ProcessLookupError):
                    continue
                last_cpu, last_vcsw = previous.get(pid, (0, 0))
                if i:
                    totals[index] += cpu - last_cpu
                    switches += max(0, vcsw - last_vcsw)
                previous[pid] = cpu, vcsw
        memory.append(rss / 2**20)
    elapsed = time.monotonic() - start_time
    app_cpu, collector_cpu = [ns * 1e-7 / elapsed for ns in totals]
    return (app_cpu + collector_cpu, app_cpu, collector_cpu, max(memory),
            median(memory[len(memory) // 2:]), switches / elapsed)


@contextmanager
def trace_calls(env):
    rule = "type='method_call',interface='io.github.iamkaf.Kounter'"
    with (tempfile.TemporaryFile() as trace,
          start("dbus-monitor", "--session", rule, env=env, stdout=trace) as monitor):
        wait_for(monitor, trace, b"NameAcquired")
        yield monitor, trace


def trial(directory, page, seconds, tick, work):
    # No service activation on the private bus, including desktop portals.
    config = work / "bus.conf"
    config.write_text(f"""<busconfig><type>session</type><listen>unix:tmpdir={work}</listen>
        <policy context="default"><allow user="*"/><allow own="*"/>
        <allow send_destination="*" eavesdrop="true"/>
        <allow eavesdrop="true"/></policy></busconfig>""")
    with (start("Xvfb", "-displayfd", "1", "-screen", "0", "1280x960x24",
                "-nolisten", "tcp", stdout=sp.PIPE, stderr=sp.DEVNULL) as server,
          start("dbus-daemon", "--nofork", "--print-address", f"--config-file={config}",
                stdout=sp.PIPE, stderr=sp.DEVNULL) as bus):
        display = ":" + ready(server)
        env = dict(os.environ, DISPLAY=display, DBUS_SESSION_BUS_ADDRESS=ready(bus),
                   XDG_CONFIG_HOME=str(work), XDG_STATE_HOME=str(work),
                   XDG_SESSION_TYPE="x11", KOUNTER_TIMING="1")
        env.pop("WAYLAND_DISPLAY", None)
        with (tempfile.TemporaryFile() as log,
              start(directory / "kounter-collector", "--tick", str(tick), env=env, stderr=log) as collector):
            wait_for(collector, log, b"kounter-collector: serving")
            launch = time.time()
            with start(directory / "kounter", env=env, stderr=log) as app:
                match = wait_for(app, log, rb"first data at .*? \(epoch ([\d.]+)\)")
                startup = (float(match[1]) - launch) * 1000
                # Confirm the requested view actually queried the collector.
                with trace_calls(env) as (monitor, trace):
                    window = select_page(display, page)
                    if page in ("processes", "cpu"):
                        wait_for(monitor, trace, b"uint32 0\n" if page == "processes" else b'string "cpu0"')
                # Hidden trials start once the process scan demand has expired.
                time.sleep(3 + (max(10, 3 * tick / 1000) if window else 0))
                if window:
                    with trace_calls(env) as (monitor, trace):
                        row = measure(app, collector, seconds)
                        if b"method call" in os.pread(trace.fileno(), 65536, 0):
                            raise RuntimeError("Collector queried while hidden")
                        select_page(display, page, restore=window)
                        wait_for(monitor, trace, b"member=Processes")
                        return (*row, startup)
                return (*measure(app, collector, seconds), startup)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, nargs="+", default=[Path("target/release")])
    parser.add_argument("--pages", choices=[*PAGES, "paused", "hidden"], nargs="+", default=list(PAGES))
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--tick", type=int, default=1000)
    args = parser.parse_args()
    if min(args.seconds, args.runs) < 1 or not 250 <= args.tick <= 5000:
        parser.error("positive runs and seconds required, tick must be 250..5000 ms")

    def show(label, directory, page, row):
        print(f"{label:>6} {str(directory):>18} {page:>10}", *(f"{x:8.2f}" for x in row), flush=True)

    print(f"{args.seconds}s, {args.tick}ms tick, CPU % of one core, RSS MiB, voluntary switches/s")
    print("   run                bin       page   total%     app%    coll%     peak   steady   vcsw/s first_ms")
    results = {(d, p): [] for d in args.bin for p in args.pages}
    for n in range(args.runs):
        for page in args.pages:
            for directory in (reversed(args.bin) if n % 2 else args.bin):
                with tempfile.TemporaryDirectory() as tmp:
                    row = trial(directory, page, args.seconds, args.tick, Path(tmp))
                results[directory, page].append(row)
                show(str(n + 1), directory, page, row)
    for (directory, page), rows in results.items():
        show("median", directory, page, map(median, zip(*rows)))


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    main()
