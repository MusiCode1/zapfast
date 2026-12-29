"""Opens, hides, closes and brings back the demo's windows on a real desktop,
and tells how often each one drew meanwhile.

    DESK=<dir> desk.py <x11|sway|gnome|kwin> <binary>
"""

import collections
import json
import os
import pathlib
import subprocess
import sys
import time

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

DESK = pathlib.Path(os.environ["DESK"])
MAIN, ONE, TWO = "ZapFast", "Grace Hopper", "Family"
bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def call(name, path, interface, method, args=None):
    return bus.call_sync(
        name, path, interface, method, args, None, 0, 10000, None
    ).unpack()


def run(*command, check=True):
    done = subprocess.run(command, capture_output=True, text=True)
    if check and done.returncode:
        print("  !", " ".join(command), done.stdout, done.stderr, flush=True)
    return done.stdout


class X11:
    def windows(self):
        found = []
        active = run("xdotool", "getactivewindow", check=False).strip()
        for line in run("wmctrl", "-lGx", check=False).splitlines():
            number, _, x, y, w, h, _, _, title = line.split(None, 8)
            number = str(int(number, 16))
            state = run("xprop", "-id", number, "WM_STATE", check=False)
            found.append(
                dict(
                    id=number,
                    title=title,
                    focused=number == active,
                    hidden="Iconic" in state,
                    at=[int(x), int(y), int(w), int(h)],
                )
            )
        return found

    def close(self, window):
        run("wmctrl", "-i", "-c", hex(int(window["id"])))

    def hide(self, window):
        run("xdotool", "windowminimize", window["id"])

    def show(self, window):
        run("xdotool", "windowactivate", window["id"])

    focus = show

    def type(self, text):
        run("xdotool", "type", "--delay", "30", text)

    def shot(self, path):
        run("import", "-window", "root", str(path))


class Sway:
    def windows(self):
        found = []

        def walk(node, workspace, shown):
            if node["type"] == "workspace":
                workspace, shown = node["name"], None
            if node.get("pid") and not node.get("nodes"):
                at = node["rect"]
                found.append(
                    dict(
                        id=str(node["id"]),
                        title=node["name"] or "",
                        focused=node["focused"],
                        hidden=not node.get("visible"),
                        at=[at["x"], at["y"], at["width"], at["height"]],
                    )
                )
            for child in node.get("nodes", []) + node.get("floating_nodes", []):
                walk(child, workspace, shown)

        walk(json.loads(run("swaymsg", "-t", "get_tree", "-r")), None, None)
        return found

    def do(self, window, what):
        run("swaymsg", f"[con_id={window['id']}] {what}")

    def close(self, window):
        self.do(window, "kill")

    def hide(self, window):
        self.do(window, "move container to workspace 9")

    def show(self, window):
        self.do(window, "move container to workspace 1")
        self.do(window, "focus")

    def focus(self, window):
        self.do(window, "focus")

    def type(self, text):
        run("wtype", "-d", "30", text)

    def shot(self, path):
        run("grim", str(path))


class Gnome:
    FIND = (
        "const find = id => global.get_window_actors().map(a => a.meta_window)"
        ".find(w => String(w.get_id()) === id);"
        "const now = global.display.get_current_time_roundtrip();"
    )

    def eval(self, code):
        ok, result = call(
            "org.gnome.Shell",
            "/org/gnome/Shell",
            "org.gnome.Shell",
            "Eval",
            GLib.Variant("(s)", (code,)),
        )
        if not ok:
            print("  ! eval", code[-200:], result, flush=True)
        return json.loads(result) if ok and result else None

    def windows(self):
        return self.eval(
            "global.get_window_actors().map(a => a.meta_window)"
            ".filter(w => w.get_window_type() === 0).map(w => {"
            "const r = w.get_frame_rect(); return {id: String(w.get_id()),"
            "title: w.get_title() || '', focused: w.has_focus(),"
            "hidden: w.minimized, at: [r.x, r.y, r.width, r.height]}})"
        )

    def do(self, window, what):
        self.eval(
            f"(() => {{ {self.FIND} const w = find('{window['id']}'); {what}; return 1 }})()"
        )

    def close(self, window):
        self.do(window, "w.delete(now)")

    def hide(self, window):
        self.do(window, "w.minimize()")

    def show(self, window):
        self.do(window, "w.activate(now)")

    focus = show

    def type(self, text):
        self.eval(
            "(() => { const C = imports.gi.Clutter;"
            "globalThis.deskKeys ??= C.get_default_backend().get_default_seat()"
            ".create_virtual_device(C.InputDeviceType.KEYBOARD_DEVICE);"
            "let at = 0; for (const c of " + json.dumps(text) + ") {"
            "const key = C.unicode_to_keysym(c.codePointAt(0));"
            "imports.gi.GLib.timeout_add(0, at += 30, () => {"
            "deskKeys.notify_keyval(imports.gi.GLib.get_monotonic_time(), key, 1);"
            "deskKeys.notify_keyval(imports.gi.GLib.get_monotonic_time(), key, 0);"
            "return false }) } return 1 })()"
        )

    def shot(self, path):
        call(
            "org.gnome.Shell.Screenshot",
            "/org/gnome/Shell/Screenshot",
            "org.gnome.Shell.Screenshot",
            "Screenshot",
            GLib.Variant("(bbs)", (False, False, str(path))),
        )


class Kwin:
    count = 0

    def script(self, code, answers=False):
        self.count += 1
        path = DESK / f"script{self.count}.js"
        path.write_text(code)
        report = DESK / "report"
        report.unlink(missing_ok=True)
        (number,) = call(
            "org.kde.KWin",
            "/Scripting",
            "org.kde.kwin.Scripting",
            "loadScript",
            GLib.Variant("(ss)", (str(path), f"desk{self.count}")),
        )
        call(
            "org.kde.KWin",
            f"/Scripting/Script{number}",
            "org.kde.kwin.Script",
            "run",
        )
        for _ in range(50 if answers else 0):
            if report.exists():
                return json.loads(report.read_text())
            time.sleep(0.1)

    def windows(self):
        return self.script(
            "callDBus('rocks.zapfast.Desk', '/', 'rocks.zapfast.Desk', 'Report',"
            "JSON.stringify(workspace.windowList().filter(w => w.normalWindow)"
            ".map(w => ({id: String(w.internalId), title: w.caption,"
            "focused: w.active, hidden: w.minimized,"
            "at: [w.frameGeometry.x, w.frameGeometry.y,"
            "w.frameGeometry.width, w.frameGeometry.height]}))))",
            answers=True,
        )

    def do(self, window, what):
        self.script(
            "const w = workspace.windowList().find(w => String(w.internalId)"
            f" === '{window['id']}'); {what}"
        )

    def close(self, window):
        self.do(window, "w.closeWindow()")

    def hide(self, window):
        self.do(window, "w.minimized = true")

    def show(self, window):
        self.do(window, "w.minimized = false; workspace.activeWindow = w")

    focus = show
    type = None

    def shot(self, path):
        raw = path.with_suffix(".raw")
        with open(raw, "wb") as out:
            fds = Gio.UnixFDList.new_from_array([os.dup(out.fileno())])
            answer, _ = bus.call_with_unix_fd_list_sync(
                "org.kde.KWin",
                "/org/kde/KWin/ScreenShot2",
                "org.kde.KWin.ScreenShot2",
                "CaptureWorkspace",
                GLib.Variant("(a{sv}h)", ({}, 0)),
                None,
                0,
                10000,
                fds,
                None,
            )
        size = answer.unpack()[0]
        time.sleep(1)
        run(
            "convert",
            "-size",
            f"{size['width']}x{size['height']}",
            "-depth",
            "8",
            f"bgra:{raw}",
            "-alpha",
            "off",
            str(path),
        )
        raw.unlink()


desk = dict(x11=X11, sway=Sway, gnome=Gnome, kwin=Kwin)[sys.argv[1]]()
log = open(DESK / "app.log", "w+")
app = subprocess.Popen(
    [sys.argv[2], "--demo", "--demo-page", "chat-windows"],
    stdout=log,
    stderr=log,
    env=dict(os.environ, RUST_LOG="warn,zapfast=info", RUST_BACKTRACE="1"),
)
shots = 0


def drawn(since):
    counts = collections.Counter()
    for line in (DESK / "app.log").read_text(errors="replace").splitlines():
        if line.startswith("TRACE "):
            _, at, what = line.split(None, 2)
            if int(at) >= since:
                counts[what] += 1
    return dict(sorted(counts.items()))


def find(title):
    for window in desk.windows() or []:
        if window["title"].startswith(title) or (
            title == MAIN and window["title"].endswith(MAIN)
        ):
            return window
    print(f"  ! no window {title}", flush=True)


def busy(name):
    """How often the windows draw when a chat has something new all the time."""
    flag = DESK / "busy"
    flag.touch()
    phase(name, picture=False)
    flag.unlink()


def phase(name, seconds=4, picture=True):
    """Lets the change settle, then counts what is drawn."""
    global shots
    time.sleep(2)
    since = time.time_ns() // 1_000_000
    time.sleep(seconds)
    counts = {k: round(v / seconds, 1) for k, v in drawn(since).items()}
    print(f"\n{name}\n  drawn per second: {counts}  running: {app.poll() is None}")
    for w in desk.windows() or []:
        marks = "".join(
            [" focused" * w["focused"], " hidden" * bool(w["hidden"])]
        )
        print(f"  - {w['title']!r} {w['at']}{marks}")
    if not picture:
        return
    shots += 1
    try:
        desk.shot(DESK / f"{shots:02}-{name.replace(' ', '-')}.png")
    except Exception as error:
        print("  ! no picture:", error)
    sys.stdout.flush()


def tray():
    call(
        (DESK / "item").read_text(),
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
        "Activate",
        GLib.Variant("(ii)", (0, 0)),
    )


def on(title, what):
    if window := find(title):
        getattr(desk, what)(window)


def steps():
    time.sleep(6)
    phase("opened")
    busy("a busy chat with all open")
    on(MAIN, "hide")
    phase("main hidden by the desktop")
    busy("a busy chat with main hidden")
    if desk.type:
        on(ONE, "focus")
        time.sleep(1)
        desk.type("typed while the main window is hidden")
        phase("typed with main hidden")
    on(MAIN, "show")
    phase("main shown again")
    if desk.type:
        on(TWO, "focus")
        time.sleep(1)
        desk.type("typed with all of them open")
        phase("typed with all open")
    on(MAIN, "close")
    phase("main closed")
    busy("a busy chat with main closed")
    on(ONE, "hide")
    phase("first chat hidden without main")
    on(ONE, "show")
    on(TWO, "hide")
    phase("second chat hidden without main")
    on(TWO, "show")
    tray()
    phase("main back from the tray")
    on(ONE, "focus")
    tray()
    phase("main hidden from the tray")
    tray()
    phase("main back again")
    on(MAIN, "hide")
    on(ONE, "close")
    phase("first chat closed with main hidden")
    on(MAIN, "show")
    on(MAIN, "close")
    phase("main closed with one chat")
    on(TWO, "close")
    phase("last chat closed")
    tray()
    phase("main from nothing")


try:
    steps()
except Exception as error:
    print("  ! stopped:", repr(error), flush=True)
finally:
    print("\nexit code before the end:", app.poll())
    app.terminate()
    app.wait(20)
    text = (DESK / "app.log").read_text(errors="replace")
    rest = [l for l in text.splitlines() if not l.startswith("TRACE ")]
    print("\n".join(["", "the app's own log", *rest[-60:]]))
lost = text.count("Failed to find texture")
print(f"\npictures missing when they were painted: {lost}")
