"""Opens, hides, closes and brings back the demo's windows on a Windows desktop,
checks each step, and tells how often each window drew meanwhile.

    python chat-windows-win.py <binary> <output directory> [page,...] [look] [rtl]

Needs an interactive session and nothing but Python. With `look` it only takes
pictures of the page, in the window it starts with and in a new one: a demo
gets its theme too late for the first to be made transparent. With `rtl` it
clicks where a right-to-left language, such as Hebrew, puts the chat list.
"""

import collections
import ctypes
import os
import pathlib
import struct
import subprocess
import sys
import time
import zlib
from ctypes import wintypes as w

BINARY = pathlib.Path(sys.argv[1]).resolve()
DESK = pathlib.Path(sys.argv[2]).resolve()
PAGE = sys.argv[3] if len(sys.argv) > 3 else "chat-windows"
LOOK = "look" in sys.argv[4:]
RTL = "rtl" in sys.argv[4:]
MAIN, ONE, TWO = "ZapFast", "Grace Hopper", "Family"
# How far above the bottom edge the first entry of a chat's menu is. The menu is
# taller than the room below the chat, so it ends at that edge.
FIRST_ENTRY = 527

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
dwmapi = ctypes.WinDLL("dwmapi")

for function, result, arguments in [
    (user32.GetWindowDC, w.HDC, [w.HWND]),
    (user32.GetDC, w.HDC, [w.HWND]),
    (user32.ReleaseDC, ctypes.c_int, [w.HWND, w.HDC]),
    (user32.GetForegroundWindow, w.HWND, []),
    (user32.GetWindow, w.HWND, [w.HWND, w.UINT]),
    (user32.IsIconic, w.BOOL, [w.HWND]),
    (user32.IsZoomed, w.BOOL, [w.HWND]),
    (user32.IsWindow, w.BOOL, [w.HWND]),
    (user32.IsWindowVisible, w.BOOL, [w.HWND]),
    (user32.ShowWindow, w.BOOL, [w.HWND, ctypes.c_int]),
    (user32.SetForegroundWindow, w.BOOL, [w.HWND]),
    (user32.PostMessageW, w.BOOL, [w.HWND, w.UINT, w.WPARAM, w.LPARAM]),
    (user32.PrintWindow, w.BOOL, [w.HWND, w.HDC, w.UINT]),
    (user32.GetWindowLongPtrW, ctypes.c_ssize_t, [w.HWND, ctypes.c_int]),
    (user32.SetProcessDpiAwarenessContext, w.BOOL, [ctypes.c_void_p]),
    (user32.GetDpiForWindow, w.UINT, [w.HWND]),
    (user32.LoadKeyboardLayoutW, ctypes.c_ssize_t, [w.LPCWSTR, w.UINT]),
    (user32.VkKeyScanW, ctypes.c_short, [w.WCHAR]),
    (
        user32.SetWindowPos,
        w.BOOL,
        [w.HWND, w.HWND] + [ctypes.c_int] * 4 + [w.UINT],
    ),
    (gdi32.CreateCompatibleDC, w.HDC, [w.HDC]),
    (gdi32.CreateCompatibleBitmap, w.HBITMAP, [w.HDC, ctypes.c_int, ctypes.c_int]),
    (gdi32.SelectObject, w.HGDIOBJ, [w.HDC, w.HGDIOBJ]),
    (gdi32.DeleteObject, w.BOOL, [w.HGDIOBJ]),
    (gdi32.DeleteDC, w.BOOL, [w.HDC]),
    (
        gdi32.BitBlt,
        w.BOOL,
        [w.HDC] + [ctypes.c_int] * 4 + [w.HDC, ctypes.c_int, ctypes.c_int, w.DWORD],
    ),
    (
        gdi32.GetDIBits,
        ctypes.c_int,
        [w.HDC, w.HBITMAP, w.UINT, w.UINT, ctypes.c_void_p, ctypes.c_void_p, w.UINT],
    ),
    (
        dwmapi.DwmGetWindowAttribute,
        ctypes.c_long,
        [w.HWND, w.DWORD, ctypes.c_void_p, w.DWORD],
    ),
    (kernel32.GetProcessTimes, w.BOOL, [w.HANDLE] + [ctypes.c_void_p] * 4),
]:
    function.restype, function.argtypes = result, arguments

user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
sys.stdout.reconfigure(encoding="utf-8", errors="replace")

SW_MINIMIZE, SW_RESTORE, SW_MAXIMIZE = 6, 9, 3
WM_CLOSE, WM_LBUTTONDOWN, WM_LBUTTONUP = 0x10, 0x201, 0x202
TRAY_MESSAGE = 6002  # tray-icon's WM_USER_TRAYICON
ENUM = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)

DESK.mkdir(parents=True, exist_ok=True)
failed, shots = [], 0


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [
        ("wVk", w.WORD),
        ("wScan", w.WORD),
        ("dwFlags", w.DWORD),
        ("time", w.DWORD),
        ("dwExtraInfo", ctypes.c_size_t),
    ]


class MOUSEINPUT(ctypes.Structure):
    _fields_ = [
        ("dx", w.LONG),
        ("dy", w.LONG),
        ("mouseData", w.DWORD),
        ("dwFlags", w.DWORD),
        ("time", w.DWORD),
        ("dwExtraInfo", ctypes.c_size_t),
    ]


class INPUT(ctypes.Structure):
    class Either(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT)]

    _anonymous_ = ("either",)
    _fields_ = [("type", w.DWORD), ("either", Either)]


def send(*inputs):
    array = (INPUT * len(inputs))(*inputs)
    sent = user32.SendInput(len(inputs), array, ctypes.sizeof(INPUT))
    if sent != len(inputs):
        print("  ! input refused", ctypes.get_last_error())


def key(code=0, scan=0, flags=0):
    event = INPUT(type=1)
    event.ki = KEYBDINPUT(code, scan, flags, 0, 0)
    return event


def type_text(text):
    """Real keys where the layout has them, and characters where not."""
    for letter in text:
        code = user32.VkKeyScanW(letter)
        if ord(letter) < 128 and code != -1 and not code >> 9:
            shift = [key(0x10)] if code >> 8 & 1 else []
            up = [key(0x10, flags=2)] if shift else []
            send(*shift, key(code & 0xFF), key(code & 0xFF, flags=2), *up)
        else:
            send(key(scan=ord(letter), flags=4), key(scan=ord(letter), flags=6))
        time.sleep(0.03)


def press(*codes):
    send(*[key(c) for c in codes], *[key(c, flags=2) for c in reversed(codes)])


def click(x, y, right=False, held=None):
    user32.SetCursorPos(int(x), int(y))
    time.sleep(0.3)
    if held:
        send(key(held))
        time.sleep(0.1)
    for flags in (8, 16) if right else (2, 4):
        event = INPUT(type=0)
        event.mi = MOUSEINPUT(0, 0, 0, flags, 0, 0)
        send(event)
        time.sleep(0.05)
    if held:
        time.sleep(0.2)
        send(key(held, flags=2))


def text_of(function, hwnd):
    buffer = ctypes.create_unicode_buffer(512)
    function(hwnd, buffer, 512)
    return buffer.value


def attribute(hwnd, number):
    value = ctypes.c_int(-1)
    result = dwmapi.DwmGetWindowAttribute(hwnd, number, ctypes.byref(value), 4)
    return value.value if result == 0 else None


def windows(hidden=False):
    """The app's own windows, from front to back."""
    found = []

    def one(hwnd, _):
        pid = w.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value != app.pid or text_of(user32.GetClassNameW, hwnd) != "Window Class":
            return True
        if not hidden and not user32.IsWindowVisible(hwnd):
            return True
        rect, client = w.RECT(), w.RECT()
        user32.GetWindowRect(hwnd, ctypes.byref(rect))
        user32.GetClientRect(hwnd, ctypes.byref(client))
        style = user32.GetWindowLongPtrW(hwnd, -20)
        found.append(
            dict(
                id=hwnd,
                title=text_of(user32.GetWindowTextW, hwnd),
                at=[rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top],
                client=[client.right, client.bottom],
                visible=bool(user32.IsWindowVisible(hwnd)),
                hidden=bool(user32.IsIconic(hwnd)),
                zoomed=bool(user32.IsZoomed(hwnd)),
                front=user32.GetForegroundWindow() == hwnd,
                # What puts a window on the taskbar: no owner, not a tool.
                taskbar=not user32.GetWindow(hwnd, 4) and not style & 0x80,
                dark=attribute(hwnd, 20),
                backdrop=attribute(hwnd, 38),
                dpi=user32.GetDpiForWindow(hwnd),
            )
        )
        return True

    user32.EnumWindows(ENUM(one), 0)
    return found


def find(title, hidden=False):
    for window in windows(hidden):
        if window["title"].startswith(title):
            return window


def png(path, width, height, bgra):
    rows = b"".join(
        b"\0" + bgra[y * width * 4 : (y + 1) * width * 4] for y in range(height)
    )
    rows = bytearray(rows)
    stride = width * 4 + 1
    for y in range(height):
        row = rows[y * stride + 1 : (y + 1) * stride]
        row[0::4], row[2::4] = row[2::4], row[0::4]
        row[3::4] = b"\xff" * width
        rows[y * stride + 1 : (y + 1) * stride] = row

    def chunk(kind, data):
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data))
        )

    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(rows), 6))
        + chunk(b"IEND", b"")
    )


def pixels(width, height, draw):
    screen = user32.GetDC(None)
    memory = gdi32.CreateCompatibleDC(screen)
    bitmap = gdi32.CreateCompatibleBitmap(screen, width, height)
    old = gdi32.SelectObject(memory, bitmap)
    drew = draw(memory, screen)
    gdi32.SelectObject(memory, old)
    header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    out = ctypes.create_string_buffer(width * height * 4)
    gdi32.GetDIBits(memory, bitmap, 0, height, out, ctypes.create_string_buffer(header), 0)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(memory)
    user32.ReleaseDC(None, screen)
    return out.raw if drew else None


def shot(name):
    global shots
    shots += 1
    width, height = user32.GetSystemMetrics(78), user32.GetSystemMetrics(79)
    left, top = user32.GetSystemMetrics(76), user32.GetSystemMetrics(77)
    data = pixels(
        width,
        height,
        lambda to, screen: gdi32.BitBlt(
            to, 0, 0, width, height, screen, left, top, 0x40CC0020
        ),
    )
    if data:
        png(DESK / f"{shots:02}-{name.replace(' ', '-')}.png", width, height, data)
    else:
        print("  ! no picture", ctypes.get_last_error())


def picture_of(window):
    """The window's own pixels, also where others cover it."""
    width, height = window["at"][2:]
    return width, height, pixels(
        width, height, lambda to, _: user32.PrintWindow(window["id"], to, 2)
    )


def check(what, ok, detail=""):
    if not ok:
        failed.append(what)
    print(f"  {'ok  ' if ok else 'FAIL'} {what}{f'  ({detail})' if detail else ''}")
    sys.stdout.flush()


def cpu():
    times = [w.FILETIME() for _ in range(4)]
    kernel32.GetProcessTimes(int(app._handle), *[ctypes.byref(t) for t in times])
    return sum((t.dwHighDateTime << 32 | t.dwLowDateTime) / 1e7 for t in times[2:])


def drawn(since):
    counts = collections.Counter()
    for line in (DESK / "app.log").read_text(errors="replace").splitlines():
        if line.startswith("TRACE "):
            _, at, what = line.split(None, 2)
            if int(at) >= since:
                counts[what] += 1
    return counts


def phase(name, seconds=3, picture=True, settle=1.5):
    """Lets the change settle, then counts what is drawn. Every window is
    asked to draw five times a second."""
    time.sleep(settle)
    since, before = time.time_ns() // 1_000_000, cpu()
    time.sleep(seconds)
    rates = {k: round(v / seconds, 1) for k, v in sorted(drawn(since).items())}
    used = round((cpu() - before) / seconds * 100)
    running = app.poll() is None
    print(f"\n{name}\n  drawn per second: {rates}  cpu: {used}%  running: {running}")
    for one in windows():
        marks = "".join(
            f" {mark}" for mark in ("front", "hidden", "zoomed", "taskbar") if one[mark]
        )
        print(
            f"  - {one['title']!r} {one['at']} client {one['client']}{marks}"
            f" dark={one['dark']} backdrop={one['backdrop']} dpi={one['dpi']}"
        )
    if picture:
        shot(name)
    check("still running", running)
    return rates


def busy(name):
    """How often the windows draw while a chat always has something new."""
    flag = DESK / "busy"
    flag.touch()
    rates = phase(name, picture=False, settle=1)
    flag.unlink()
    return rates


def chats(rates):
    return [v for k, v in rates.items() if k.startswith("chat")]


def act(title, what):
    window = find(title)
    if not window:
        check(f"{what} {title}", False, "no such window")
        return
    if what == "close":
        user32.PostMessageW(window["id"], WM_CLOSE, 0, 0)
    elif what == "front":
        user32.SetForegroundWindow(window["id"])
        time.sleep(0.5)
        if user32.GetForegroundWindow() != window["id"]:
            click(window["at"][0] + 200, window["at"][1] + 12)
            time.sleep(0.5)
        check(f"{title} has the focus", user32.GetForegroundWindow() == window["id"])
    else:
        how = {"minimize": SW_MINIMIZE, "restore": SW_RESTORE, "maximize": SW_MAXIMIZE}
        user32.ShowWindow(window["id"], how[what])


def tray():
    """A click on the tray icon, as Windows tells the app of one."""
    found = []

    def one(hwnd, _):
        pid = w.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if pid.value == app.pid and text_of(user32.GetClassNameW, hwnd) == "tray_icon_app":
            found.append(hwnd)
        return True

    user32.EnumWindows(ENUM(one), 0)
    if not found:
        check("a tray icon", False)
        return
    # Whoever has the last input may hand the foreground on; the shell does.
    user32.AllowSetForegroundWindow(app.pid)
    for message in (WM_LBUTTONDOWN, WM_LBUTTONUP):
        user32.PostMessageW(found[0], TRAY_MESSAGE, 0, message)
        time.sleep(0.05)


def points(window, number):
    """Pixels for a distance measured on a screen at 100%."""
    return round(number * window["dpi"] / 96)


def composer(window):
    """The pixels of the composer's last line, clear of its edge, which changes
    with the focus. Any text also takes the place of the placeholder."""
    width, height, data = picture_of(window)
    low, high, left, right = [points(window, n) for n in (85, 61, 90, 70)]
    return [
        data[(y * width + x) * 4 : (y * width + x) * 4 + 3]
        for y in range(height - low, height - high)
        for x in range(left, width - right)
    ]


def typed(title, text, name, using=None):
    """Types into the window, tells whether its composer shows more, and empties
    it again: a draft would move the chat up the list."""
    act(title, "front")
    window = find(title)
    x, y, width, height = window["at"]
    click(x + width // 2, y + height - points(window, 73))
    time.sleep(0.6)
    before = composer(window)
    began = time.time()
    (using or type_text)(text)
    took = time.time() - began
    time.sleep(1)
    changed = sum(a != b for a, b in zip(before, composer(find(title))))
    check(f"{title} shows {text!r}", changed > 150, f"{changed} pixels, {took:.1f}s")
    shot(name)
    press(0x11, 0x41)
    press(0x08)
    time.sleep(0.6)
    left = sum(a != b for a, b in zip(before, composer(find(title))))
    check("and is empty again", left < 150, f"{left} pixels")


def german_at(_):
    """AltGr+Q, then Ctrl+Alt+Q, on a German keyboard: each types an @."""
    window = user32.GetForegroundWindow()
    layout = user32.LoadKeyboardLayoutW("00000407", 0)
    user32.PostMessageW(window, 0x50, 0, layout)  # WM_INPUTLANGCHANGEREQUEST
    time.sleep(1)
    type_scan(0x10, [(0x38, 1)])
    type_scan(0x39)
    type_scan(0x10, [(0x1D, 0), (0x38, 0)])


def type_scan(scan, held=()):
    """A physical key, with the ones held (scan code, extended) around it."""
    send(*[key(scan=s, flags=8 | e) for s, e in held])
    time.sleep(0.1)
    send(key(scan=scan, flags=8), key(scan=scan, flags=10))
    time.sleep(0.1)
    send(*[key(scan=s, flags=10 | e) for s, e in reversed(held)])
    time.sleep(0.2)


def across(window, distance):
    """That far from the edge the chat list is at."""
    x, _, width, _ = window["at"]
    distance = points(window, distance)
    return x + width - distance if RTL else x + distance


def row(title, **how):
    """Clicks a chat in the main window's list."""
    main = find(MAIN)
    down = points(main, {ONE: 356, TWO: 560}[title])
    click(across(main, 210), main["at"][1] + down, **how)


def opened(title, how):
    phase(f"{title} opened {how}")
    check(f"{title} has a window", bool(find(title)))
    check("in front", (find(title) or {}).get("front"))


def open_from_menu(title):
    act(MAIN, "front")
    row(title, right=True)
    time.sleep(1)
    shot(f"menu of {title}")
    main = find(MAIN)
    _, y, _, height = main["at"]
    click(across(main, 270), y + height - points(main, FIRST_ENTRY))
    opened(title, "from the menu")


def open_with_ctrl(title):
    act(MAIN, "front")
    row(title, held=0x11)
    opened(title, "with Ctrl")


def resize(width, height):
    for number, window in enumerate(reversed(windows())):
        at = 40 + number * 40
        user32.SetWindowPos(window["id"], None, at, at, width, height, 0x14)


def pictures(prefix):
    for one in windows():
        width, height, data = picture_of(one)
        if data:
            name = "main" if one["title"].startswith(MAIN) else one["title"].split()[0]
            png(DESK / f"window-{prefix}-{name}.png", width, height, data)


def look():
    """The page in a window made once its theme is known."""
    for title in (ONE, TWO, MAIN):
        act(title, "close")
        time.sleep(1)
    tray()
    phase("main from nothing")
    open_from_menu(ONE)
    phase("a window over the new main one")
    pictures("new")
    act(MAIN, "close")
    phase("the chat alone")
    pictures("alone")


def steps():
    deadline = time.time() + 40
    while len(windows()) < 3 and time.time() < deadline and app.poll() is None:
        time.sleep(0.5)
    time.sleep(3)
    rates = phase("opened")
    found = windows()
    check("three windows", len(found) == 3, str([one["title"] for one in found]))
    check("each on the taskbar", all(one["taskbar"] for one in found))
    check("title bars alike", len({one["dark"] for one in found}) == 1)
    pictures("first")
    if LOOK:
        return look()
    check("chats draw", min(chats(rates), default=0) >= 1)
    fast = chats(busy("a busy chat with all open"))
    check("busy chats draw", min(fast, default=0) >= 10, str(fast))

    act(MAIN, "minimize")
    rates = phase("main minimized")
    check("main is minimized", (find(MAIN) or {}).get("hidden"))
    check("chats stay open", bool(find(ONE) and find(TWO)))
    check("chats draw", min(chats(rates), default=0) >= 1)
    slow = chats(busy("a busy chat with main minimized"))
    check("busy chats draw as before", min(slow, default=0) >= 0.7 * min(fast), str(slow))
    typed(ONE, "Main is minimized, and שלום", "typed with main minimized")
    typed(ONE, "A longer text, which goes on until it takes " + "another line " * 9, "typed lines")
    act(MAIN, "restore")
    phase("main restored")
    typed(TWO, "Typed with all of them open", "typed with all open")
    # On a scaled screen it can reach below the taskbar.
    user32.SetWindowPos(find(MAIN)["id"], None, 200, 10, 0, 0, 0x15)
    typed(MAIN, "Typed in the main window", "typed in main")
    typed(TWO, "@ @", "an at sign on a German keyboard", german_at)

    before = find(TWO)["at"]
    act(TWO, "maximize")
    rates = phase("a chat maximized")
    check("it is", (find(TWO) or {}).get("zoomed"))
    act(TWO, "restore")
    time.sleep(1)
    check("back at its size", find(TWO)["at"] == before, f"{before} {find(TWO)['at']}")

    act(MAIN, "close")
    rates = phase("main closed")
    check("main is gone", find(MAIN) is None)
    check("chats stay open", bool(find(ONE) and find(TWO)))
    check("chats draw", min(chats(rates), default=0) >= 1)
    slow = chats(busy("a busy chat with main closed"))
    check("busy chats draw as before", min(slow, default=0) >= 0.7 * min(fast), str(slow))
    typed(ONE, "The main window is closed", "typed with main closed")
    act(ONE, "minimize")
    rates = phase("first chat minimized without main")
    check("the other draws", max(chats(rates), default=0) >= 1)
    act(TWO, "minimize")
    phase("all minimized without main", picture=False)
    act(ONE, "restore")
    rates = phase("first chat restored")
    check("it draws", max(chats(rates), default=0) >= 1)
    act(TWO, "restore")

    tray()
    phase("main back from the tray")
    check("main is back in front", (find(MAIN) or {}).get("front"))
    tray()
    phase("main hidden from the tray")
    check("main is gone", find(MAIN) is None)
    check("chats stay open", bool(find(ONE) and find(TWO)))
    act(ONE, "front")
    tray()
    phase("main back over a chat")
    check("main is back in front", (find(MAIN) or {}).get("front"))

    act(MAIN, "minimize")
    act(ONE, "close")
    phase("first chat closed with main minimized")
    check("it is gone", find(ONE) is None and bool(find(TWO)))
    act(MAIN, "restore")
    time.sleep(1)
    act(MAIN, "close")
    time.sleep(2)
    act(TWO, "minimize")
    time.sleep(1)
    act(TWO, "close")
    phase("last chat closed while minimized")
    check("no window is left", not windows(), str([one["title"] for one in windows()]))
    tray()
    phase("main from nothing")
    check("main alone", [one["title"].startswith(MAIN) for one in windows()] == [True])
    check("in front", (find(MAIN) or {}).get("front"))

    open_from_menu(ONE)
    act(MAIN, "front")
    row(ONE)
    phase("its chat clicked in the main window")
    check("its window comes forward", (find(ONE) or {}).get("front"))
    open_with_ctrl(TWO)

    # Small, so that drawing without a graphics card is not what limits them.
    resize(420, 420)
    small = chats(busy("small and busy with all open"))
    act(MAIN, "minimize")
    slow = chats(busy("small and busy with main minimized"))
    check("as often as before", min(slow, default=0) >= 0.7 * min(small), f"{small} {slow}")
    act(MAIN, "restore")
    time.sleep(1)
    act(MAIN, "close")
    slow = chats(busy("small and busy with main closed"))
    check("as often as before", min(slow, default=0) >= 0.7 * min(small), f"{small} {slow}")


# Only for this session: lets the script bring windows forward as a click does.
user32.SystemParametersInfoW(0x2001, 0, None, 0)
log = open(DESK / "app.log", "w+")
app = subprocess.Popen(
    [str(BINARY), "--demo", "--demo-page", PAGE],
    stdin=subprocess.DEVNULL,
    stdout=log,
    stderr=log,
    cwd=BINARY.parent,
    env=dict(os.environ, DESK=str(DESK), RUST_LOG="warn,zapfast=info", RUST_BACKTRACE="1"),
    creationflags=0x08000000,  # no console window of its own
)
try:
    steps()
except Exception as error:
    failed.append(repr(error))
    print("  ! stopped:", repr(error), flush=True)
    raise
finally:
    print("\nexit code before the end:", app.poll())
    app.terminate()
    app.wait(20)
    text = (DESK / "app.log").read_text(errors="replace")
    lost = text.count("Failed to find texture")
    check("every picture was there to paint", not lost, f"{lost} missing")
    rest = [line for line in text.splitlines() if not line.startswith("TRACE ")]
    print("\n".join(["", "the app's own log", *rest[:20], "...", *rest[-20:]]))
    print(f"\n{len(failed)} failed", *failed, sep="\n  - ")
sys.exit(bool(failed))
