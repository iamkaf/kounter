#!/usr/bin/python3 -I
"""Plasma's System Monitor and Kounter side by side on their Processes screens while thousands
of idle processes start and then all exit at once: does either window freeze?

System Monitor answers D-Bus calls on its UI thread, so the time it takes to answer a property
read, asked every 100 ms, is how long its window was frozen. Kounter answers D-Bus on a thread of
its own, so for it (and for both, to compare) the script records each second how much CPU the UI
thread used: a UI thread can only freeze its window by being busy or blocked.

Usage: tools/freeze-test.py (needs Kounter and System Monitor installed, a collector running,
python3-dbus and gi). It restarts System Monitor on its Processes page (and once more at the end,
minimized), opens Kounter, and clicks Kounter's Processes tab and "Flat" through the RemoteDesktop
portal like tools/window-test.py does, so ask before running it on someone's machine. It takes
about three minutes; the processes are `sleep 600`, ended by the script.
"""
import importlib.util, os, signal, statistics, subprocess, threading, time
from gi.repository import Gio, GLib

spec = importlib.util.spec_from_file_location(
    "wt", os.path.join(os.path.dirname(os.path.abspath(__file__)), "window-test.py"))
wt = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wt)
HZ = os.sysconf("SC_CLK_TCK")
SM = "org.kde.plasma-systemmonitor"


def win(cls, js):
    q = f'for (const w of workspace.windowList()) if (String(w.resourceClass)=="{cls}") {{ {js} }}'
    return [line for line in wt.kwin(q) if line]


def bus_pid(name):
    out = subprocess.run(["busctl", "--user", "status", name], capture_output=True, text=True).stdout
    return next((int(line[4:]) for line in out.splitlines() if line.startswith("PID=")), None)


def ticks(path):
    try:
        with open(path) as f:
            s = f.read().rsplit(")", 1)[1].split()
        return int(s[11]) + int(s[12])
    except OSError:
        return 0


def quit_system_monitor():
    subprocess.run(["busctl", "--user", "call", SM, "/MainApplication",
                    "org.qtproject.Qt.QCoreApplication", "quit"], capture_output=True)
    time.sleep(2)


class Probe(threading.Thread):
    """System Monitor's reply times, ms, with when each call was made."""

    def __init__(self):
        super().__init__(daemon=True)
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.replies, self.stop = [], False

    def run(self):
        args = GLib.Variant("(ss)", ("org.qtproject.Qt.QCoreApplication", "applicationName"))
        while not self.stop:
            t0 = time.monotonic()
            try:
                self.bus.call_sync(SM, "/MainApplication", "org.freedesktop.DBus.Properties", "Get",
                                   args, None, Gio.DBusCallFlags.NONE, 60_000, None)
            except GLib.Error:
                pass
            t1 = time.monotonic()
            self.replies.append((t0, (t1 - t0) * 1000))
            time.sleep(max(0.0, 0.1 - (t1 - t0)))


def main():
    if win(wt.APP_ID, 'out("x");'):
        raise SystemExit("close Kounter's window first")
    # System Monitor takes its page only when it starts.
    quit_system_monitor()
    subprocess.Popen(["plasma-systemmonitor", "--page-name", "Processes"], start_new_session=True,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    app = subprocess.Popen(["kounter"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    sleepers, rows = [], []
    home = None
    try:
        for _ in range(100):
            if win(SM, 'out("x");') and win(wt.APP_ID, 'out("x");'):
                break
            time.sleep(0.1)
        else:
            raise SystemExit("a window didn't appear")
        time.sleep(1)
        win(wt.APP_ID, "w.frameGeometry={x:0,y:0,width:960,height:1034}; workspace.activeWindow=w;")
        win(SM, "w.frameGeometry={x:960,y:0,width:960,height:1034};")
        time.sleep(1)
        wt.portal_start()
        home = wt.cursor()
        wt.move_to(154, 58)  # Processes tab
        wt.click()
        time.sleep(1)
        wt.move_to(800, 58)  # Open the process view menu.
        wt.click()
        wt.key("down")
        wt.key("down")
        wt.key("enter")  # Flat, as in System Monitor.
        wt.move_to(300, 17)  # Kounter's title bar, over neither list
        time.sleep(2)

        sm, coll = bus_pid(SM), bus_pid("io.github.iamkaf.Kounter")
        paths = [f"/proc/{sm}/task/{sm}/stat", f"/proc/{app.pid}/task/{app.pid}/stat", f"/proc/{coll}/stat"]
        probe = Probe()
        probe.start()

        def measure(name, seconds):
            prev, t_prev, t_start = [ticks(p) for p in paths], time.monotonic(), time.monotonic()
            cpu = []
            for _ in range(seconds):
                time.sleep(1)
                cur, now = [ticks(p) for p in paths], time.monotonic()
                cpu.append([100 * (c - p) / HZ / (now - t_prev) for c, p in zip(cur, prev)])
                prev, t_prev = cur, now
            replies = [ms for t, ms in probe.replies if t_start <= t < now]
            rows.append((name, sum(1 for d in os.listdir("/proc") if d.isdigit()),
                         max(replies), sum(ms for ms in replies if ms > 100) / 1000, seconds,
                         max(c[0] for c in cpu), max(c[1] for c in cpu),
                         statistics.mean(c[2] for c in cpu)))
            print(f"{name}: done", flush=True)

        measure("as it was", 20)
        for total, name in ((2000, "+2,000 idle processes"), (5000, "+5,000"), (10000, "+10,000")):
            while len(sleepers) < total:
                sleepers.append(os.posix_spawn("/usr/bin/sleep", ["sleep", "600"], os.environ))
            measure(name, 30)
        for p in sleepers:
            os.kill(p, signal.SIGTERM)
        for p in sleepers:
            os.waitpid(p, 0)
        sleepers.clear()
        measure("all 10,000 exit at once", 15)
        probe.stop = True
    finally:
        for p in sleepers:
            os.kill(p, signal.SIGTERM)
        if home:
            wt.move_to(*home)
        wt.portal_close()
        app.terminate()
        app.wait()
        # System Monitor as it usually starts, minimized.
        quit_system_monitor()
        subprocess.Popen(["plasma-systemmonitor"], start_new_session=True,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(50):
            time.sleep(0.2)
            if win(SM, 'w.minimized=true; out("x");'):
                break

    print("\n| | System Monitor: longest freeze | frozen | its UI thread, busiest second "
          "| Kounter's UI thread, busiest second | collector |")
    print("|---|---|---|---|---|---|")
    for name, procs, longest, frozen, secs, sm_ui, k_ui, coll in rows:
        label = f"{name} ({procs:,} in all)"
        print(f"| {label} | {longest / 1000:.2f} s | {frozen:.1f} s of {secs} | {sm_ui:.0f}% "
              f"| {k_ui:.0f}% | {coll:.1f}% |")


main()
