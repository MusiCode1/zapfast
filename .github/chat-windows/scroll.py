"""How often the main window draws on Windows while it is scrolled, with no, one
and two chats open beside it.

    python scroll.py <binary> <output directory> [rtl]
"""

import ctypes
import os
import pathlib
import subprocess
import sys
import time

# The helpers of the test beside this folder, without its steps.
program, desk = [pathlib.Path(a).resolve() for a in sys.argv[1:3]]
desk.mkdir(parents=True, exist_ok=True)
test = pathlib.Path(__file__).resolve().parent.parent / "chat-windows-win.py"
source = test.read_text(encoding="utf-8").split("\n# Only for this session")[0]
sys.argv = ["x", str(program), str(desk), "chat-windows", *sys.argv[3:]]
exec(compile(source, str(test), "exec"))
user32.SystemParametersInfoW(0x2001, 0, None, 0)


def flush():
    dwmapi.DwmFlush()
    t = time.perf_counter()
    for _ in range(30):
        dwmapi.DwmFlush()
    return (time.perf_counter() - t) / 30 * 1000


def scroll(name, seconds=4):
    main = find(MAIN)
    act(MAIN, "front")
    x, y, wide, high = main["at"]
    user32.SetCursorPos(x + wide // 3, y + high // 2)
    time.sleep(0.5)
    since, end, step = time.time_ns() // 1_000_000, time.time() + seconds, 0
    while time.time() < end:
        event = INPUT(type=0)
        step += 1
        event.mi = MOUSEINPUT(
            0, 0, (120 if step // 25 % 2 == 0 else -120) & 0xFFFFFFFF, 0x0800, 0, 0
        )
        send(event)
        time.sleep(0.02)
    print(name, {k: round(v / seconds, 1) for k, v in sorted(drawn(since).items())})


print("screen refresh every %.1f ms" % flush())
app = subprocess.Popen(
    [str(program), "--demo"],
    stdin=subprocess.DEVNULL,
    stdout=open(desk / "app.log", "w"),
    stderr=subprocess.STDOUT,
    cwd=program.parent,
    env=dict(os.environ, DESK=str(desk)),
    creationflags=0x08000000,
)
try:
    time.sleep(7)
    user32.SetWindowPos(find(MAIN)["id"], None, 700, 10, 0, 0, 0x15)
    scroll("main alone")
    open_from_menu(ONE)
    scroll("one chat open")
    open_with_ctrl(TWO)
    scroll("two chats open")
    shot("two chats open")
    act(ONE, "close")
    act(TWO, "close")
    time.sleep(1)
    scroll("main alone again")
except BaseException as e:
    print("stopped", repr(e))
finally:
    app.terminate()
    app.wait(20)
