#!/usr/bin/python3 -I
"""Drive Kounter's real window on KDE Plasma (Wayland) and check what off-screen tests can't:
dragging, resizing, the window buttons, and that the app stops asking the collector while
minimized.

It opens a window on the desktop and moves the pointer, so ask before running it on someone's
machine. Window positions come from KWin scripts (over D-Bus); input goes through the
RemoteDesktop portal. The first run shows KDE's "remote control" prompt; approving it stores a
restore token in target/window-test/, and later runs reuse it without a prompt (revoke it in
System Settings > Application Permissions).

Usage: tools/window-test.py [--measure]   (after `cargo build --release`; needs python3-dbus
and gi). `--measure` also records the app's and the collector's CPU use over 30 s on the
Processes screen.
"""
import json, os, random, shutil, signal, subprocess, sys, tempfile
import dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK = os.path.join(REPO, "target", "window-test")
os.makedirs(WORK, exist_ok=True)
TOKEN = os.path.join(WORK, "portal-token")
APP_ID = "io.github.iamkaf.Kounter"
TITLE_Y = 27  # the title bar's middle, from the frame's top
BUTTONS = {"minimize": -86, "maximize": -52, "close": -18}  # from the frame's right edge

bus = dbus.SessionBus()
NAME = f"io.github.iamkaf.KounterTest{os.getpid()}"
_name = dbus.service.BusName(NAME, bus)


def pump(ms):
    loop = GLib.MainLoop()
    GLib.timeout_add(ms, loop.quit)
    loop.run()


# ---- KWin scripts: each one sends its lines back to us over D-Bus ----
class _Sink(dbus.service.Object):
    lines, loop = [], None

    @dbus.service.method("io.github.iamkaf.KounterTest", in_signature="s")
    def Out(self, s):
        if s == "\x04done":
            self.loop.quit()
        else:
            self.lines.append(s)


_sink = _Sink(bus, "/sink")
_scripts = [0]


def kwin(js):
    _scripts[0] += 1
    name = f"{NAME}.s{_scripts[0]}"
    src = (
        f'function out(s){{callDBus("{NAME}","/sink","io.github.iamkaf.KounterTest","Out",String(s));}}\n'
        f'function K(){{for (const w of workspace.windowList()) if (String(w.resourceClass)=="{APP_ID}") return w; return null;}}\n'
        f'try {{ {js} }} catch (e) {{ out("error: " + e); }}\nout("\\u0004done");\n'
    )
    fd, path = tempfile.mkstemp(suffix=".js", dir=WORK)
    os.write(fd, src.encode())
    os.close(fd)
    scripting = bus.get_object("org.kde.KWin", "/Scripting")
    try:
        sid = scripting.loadScript(path, name, dbus_interface="org.kde.kwin.Scripting", signature="ss")
        _sink.lines = []
        _sink.loop = GLib.MainLoop()
        GLib.timeout_add(3000, _sink.loop.quit)
        bus.get_object("org.kde.KWin", f"/Scripting/Script{sid}").run(dbus_interface="org.kde.kwin.Script")
        _sink.loop.run()
    finally:
        scripting.unloadScript(name, dbus_interface="org.kde.kwin.Scripting")
        os.unlink(path)
    return list(_sink.lines)


def window():
    r = kwin(
        'const w = K(); if (!w) out("null"); else out(JSON.stringify({f: w.frameGeometry, '
        "min: w.minimized, max: w.frameGeometry.width >= workspace.clientArea(KWin.MaximizeArea, w).width}));"
    )
    return None if not r or r[0] == "null" else json.loads(r[0])


def cursor():
    x, y = kwin('out(workspace.cursorPos.x + "," + workspace.cursorPos.y);')[0].split(",")
    return float(x), float(y)


# ---- input through the RemoteDesktop portal ----
_portal = bus.get_object("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop")
RD = dbus.Interface(_portal, "org.freedesktop.portal.RemoteDesktop")
_sender = bus.get_unique_name()[1:].replace(".", "_")
_tokens = [0]
session = None
NONE = dbus.Dictionary({}, signature="sv")


def request(method, *args, opts=None):
    _tokens[0] += 1
    token = f"kounter{os.getpid()}_{_tokens[0]}"
    path = f"/org/freedesktop/portal/desktop/request/{_sender}/{token}"
    reply = {}
    loop = GLib.MainLoop()

    def on_response(code, results):
        reply.update(code=int(code), results=results)
        loop.quit()

    match = bus.add_signal_receiver(on_response, "Response", "org.freedesktop.portal.Request", None, path)
    method(*args, dbus.Dictionary({**(opts or {}), "handle_token": token}, signature="sv"))
    GLib.timeout_add(120_000, loop.quit)
    loop.run()
    match.remove()
    if reply.get("code") != 0:
        raise SystemExit(f"the portal refused ({reply or 'timed out'})")
    return reply["results"]


def portal_start():
    global session
    r = request(RD.CreateSession, opts={"session_handle_token": f"kounter{os.getpid()}"})
    session = dbus.ObjectPath(r["session_handle"])
    opts = {"types": dbus.UInt32(3), "persist_mode": dbus.UInt32(2)}
    if os.path.exists(TOKEN):
        with open(TOKEN) as f:
            opts["restore_token"] = f.read().strip()
    request(RD.SelectDevices, session, opts=opts)
    if "restore_token" not in opts:
        print("approve KDE's remote-control prompt (once; later runs reuse the permission)", flush=True)
    r = request(RD.Start, session, "")
    if "restore_token" in r:
        fd = os.open(TOKEN, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        os.write(fd, str(r["restore_token"]).encode())
        os.close(fd)


def portal_close():
    if session:
        bus.get_object("org.freedesktop.portal.Desktop", session).Close(
            dbus_interface="org.freedesktop.portal.Session"
        )


def move_to(x, y):
    # Relative motion, corrected from where KWin says the pointer is.
    for _ in range(12):
        cx, cy = cursor()
        if abs(x - cx) < 0.6 and abs(y - cy) < 0.6:
            return
        RD.NotifyPointerMotion(session, NONE, float(x - cx), float(y - cy))
        pump(40)
    raise SystemExit(f"pointer stuck at {cursor()} on the way to {x},{y}")


def button(down):
    RD.NotifyPointerButton(session, NONE, 0x110, dbus.UInt32(int(down)))  # BTN_LEFT
    pump(30)


def click():
    button(True)
    button(False)


def drag(dx, dy, steps=20):
    button(True)
    pump(60)
    for _ in range(steps):
        RD.NotifyPointerMotion(session, NONE, dx / steps, dy / steps)
        pump(16)
    pump(100)
    button(False)
    pump(200)


KEYCODES = {
    **dict(zip("qwertyuiop", range(16, 26))),
    **dict(zip("asdfghjkl", range(30, 39))),
    **dict(zip("zxcvbnm", range(44, 51))),
    "-": 12, "backspace": 14, "enter": 28, "delete": 111,
}


def key(k):
    for state in (1, 0):
        RD.NotifyKeyboardKeycode(session, NONE, KEYCODES[k], dbus.UInt32(state))
        pump(30)


def collector_calls(seconds):
    """The methods called on the collector during the next `seconds`."""
    mon = subprocess.Popen(
        ["busctl", "--user", "monitor", "--json=short", "io.github.iamkaf.Kounter"],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    pump(int(seconds * 1000))
    mon.terminate()
    out, _ = mon.communicate(timeout=5)
    calls = []
    for line in out.splitlines():
        try:
            m = json.loads(line)
        except ValueError:
            continue
        if m.get("type") == "method_call" and m.get("destination") == "io.github.iamkaf.Kounter":
            calls.append(m.get("member"))
    return calls


def screenshot(name):
    path = os.path.join(WORK, name)
    subprocess.run(["spectacle", "-b", "-n", "-a", "-o", path], timeout=20,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return path


results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(("PASS  " if ok else "FAIL  ") + name + (f"  ({detail})" if detail else ""), flush=True)


def title_bar(f, x=500):
    return f["x"] + x, f["y"] + TITLE_Y


def press_button(name):
    f = window()["f"]
    move_to(f["x"] + f["width"] + BUTTONS[name], f["y"] + TITLE_Y)
    click()
    pump(700)


def cpu_seconds(pid):
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def processes_tests(app, coll):
    f = window()["f"]
    move_to(f["x"] + 58, f["y"] + 135)  # "Processes" in the sidebar
    click()
    pump(1500)
    # A process of our own to find and end: a copy of sleep with a name nothing else has.
    # Random, so no other command line (a shell that once mentioned it) matches the filter.
    token = "".join(random.choice("qwertyuiopasdfghjklzxcvbnm") for _ in range(10))
    sleeper = os.path.join(WORK, token)
    shutil.copy("/usr/bin/sleep", sleeper)
    child = subprocess.Popen([sleeper, "600"])
    try:
        move_to(f["x"] + f["width"] - 250, f["y"] + TITLE_Y)
        click()
        for k in token:
            key(k)
        pump(2500)  # the next tick brings the filtered list
        move_to(f["x"] + 200, f["y"] + 166)  # the first row
        click()
        pump(800)
        print(f"      selected: {screenshot('processes.png')}")
        key("delete")
        pump(300)
        key("enter")
        try:
            child.wait(3)
            check("Delete then Enter ends the selected process",
                  child.returncode == -signal.SIGTERM, f"exit {child.returncode}")
        except subprocess.TimeoutExpired:
            check("Delete then Enter ends the selected process", False, "still running after 3 s")
        move_to(f["x"] + f["width"] - 250, f["y"] + TITLE_Y)
        click()
        for _ in token:
            key("backspace")
        pump(1500)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
        os.unlink(sleeper)
    if "--measure" in sys.argv:
        # Off the table, so its rows keep updating.
        move_to(f["x"] + 600, f["y"] + TITLE_Y)
        pump(2000)
        a0, c0 = cpu_seconds(app.pid), cpu_seconds(coll.pid)
        pump(30_000)
        a1, c1 = cpu_seconds(app.pid), cpu_seconds(coll.pid)
        print(f"      Processes screen, 30 s: app {100 * (a1 - a0) / 30:.2f}% of a core, "
              f"collector {100 * (c1 - c0) / 30:.2f}%")
    move_to(f["x"] + 42, f["y"] + TITLE_Y)  # the back arrow
    click()
    pump(500)


def tests(app, coll):
    f = window()["f"]
    check("opens at 1280×960", (f["width"], f["height"]) == (1280, 960), f"{f['width']}×{f['height']}")

    move_to(*title_bar(f))
    start = cursor()
    drag(150, 90)
    end, g = cursor(), window()["f"]
    pdx, pdy, wdx, wdy = end[0] - start[0], end[1] - start[1], g["x"] - f["x"], g["y"] - f["y"]
    # The move starts on the first motion after the press, so the window trails by that step.
    check("title bar drags the window", abs(pdx - wdx) <= 10 and abs(pdy - wdy) <= 10,
          f"pointer moved {pdx:.0f},{pdy:.0f}; window {wdx:.0f},{wdy:.0f}")

    f = g
    fx, fy = f["x"] + f["width"] - 250, f["y"] + TITLE_Y
    move_to(fx, fy)
    drag(-60, 40, 10)
    g = window()["f"]
    check("pressing in the filter doesn't drag", (g["x"], g["y"]) == (f["x"], f["y"]),
          f"window moved {g['x'] - f['x']},{g['y'] - f['y']}")
    move_to(fx, fy)
    click()
    for k in "fire":
        key(k)
    pump(300)
    print(f"      typed into the filter: {screenshot('typed.png')}")
    for _ in "fire":
        key("backspace")

    # The drag may have pushed the corner off screen; put the window back.
    kwin("const w = K(); w.frameGeometry = {x: 100, y: 30, width: w.frameGeometry.width, height: w.frameGeometry.height};")
    pump(300)
    for name, ox, oy in [("corner", 2, 2), ("right edge", 2, None), ("bottom edge", None, -2)]:
        f = window()["f"]
        x = f["x"] + f["width"] + ox if ox is not None else f["x"] + f["width"] / 2
        y = f["y"] + f["height"] + oy if oy is not None else f["y"] + f["height"] / 2
        move_to(x, y)
        drag(-80 if ox is not None else 0, -50 if oy is not None else 0)
        g = window()["f"]
        want = (f["width"] - (80 if ox is not None else 0), f["height"] - (50 if oy is not None else 0))
        check(f"resizes from the {name}", (g["width"], g["height"]) == want,
              f"{f['width']}×{f['height']} → {g['width']}×{g['height']}")
    f = window()["f"]
    move_to(f["x"] + f["width"] - 1, f["y"] + f["height"] - 1)
    drag(-900, -900, 30)
    g = window()["f"]
    check("stops at the minimum size", (g["width"], g["height"]) == (960, 640), f"{g['width']}×{g['height']}")

    press_button("maximize")
    check("maximize button maximizes", window()["max"])
    press_button("maximize")
    check("maximize button restores", not window()["max"])
    for want, what in [(True, "maximizes"), (False, "restores")]:
        move_to(*title_bar(window()["f"]))
        click()
        pump(60)
        click()
        pump(700)
        check(f"double-click on the title bar {what}", window()["max"] == want)

    shown = collector_calls(5)
    check("asks the collector while shown", len(shown) >= 8, f"{len(shown)} calls in 5 s")
    press_button("minimize")
    check("minimize button minimizes", window()["min"])
    hidden = collector_calls(8)
    check("asks nothing while minimized", not hidden, f"{len(hidden)} calls in 8 s")
    kwin("const w = K(); w.minimized = false; workspace.activeWindow = w;")
    pump(400)
    back = collector_calls(3)
    check("asks again once restored", len(back) >= 4, f"{len(back)} calls in 3 s")

    # The panel widget's "Open Kounter" calls ShowApp, which raises the running app.
    kwin("K().minimized = true;")
    pump(300)
    subprocess.run(["busctl", "--user", "call", "io.github.iamkaf.Kounter", "/io/github/iamkaf/Kounter",
                    "io.github.iamkaf.Kounter", "ShowApp"], check=True, timeout=5)
    pump(500)
    w = window()
    check("ShowApp brings the window back", not w["min"], "minimized" if w["min"] else "shown")
    second = subprocess.run([os.path.join(REPO, "target/release/kounter")], timeout=10,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    check("a second copy hands over and exits", second.returncode == 0 and app.poll() is None,
          f"exit {second.returncode}")

    processes_tests(app, coll)

    press_button("close")
    try:
        app.wait(5)
        check("close button quits", app.returncode == 0, f"exit {app.returncode}")
    except subprocess.TimeoutExpired:
        check("close button quits", False, "still running after 5 s")


def main():
    if window():
        raise SystemExit("a Kounter window is already open; close it first")
    log = open(os.path.join(WORK, "run.log"), "w")
    coll = subprocess.Popen([os.path.join(REPO, "target/release/kounter-collector")], stdout=log, stderr=log)
    pump(500)
    app = subprocess.Popen([os.path.join(REPO, "target/release/kounter")], stdout=log, stderr=log)
    home = None
    try:
        for _ in range(50):
            if window():
                break
            pump(100)
        else:
            raise SystemExit("the window didn't appear")
        pump(1000)
        portal_start()
        home = cursor()
        tests(app, coll)
    finally:
        if home:
            move_to(*home)
        portal_close()
        for p in (app, coll):
            if p.poll() is None:
                p.terminate()
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()
    print(f"{sum(results)}/{len(results)} passed")
    raise SystemExit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
