"""Real pointer resize, snapping and undo on an isolated Xvfb operator."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from position import center, marks
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x, xt


def fixture(folder):
    panel = item("Resize", size=96, box=(320, 240, 640, 400))
    panel["style"] += ";background-color:#00ff00;"
    panel["extension"] = {"kept": True}
    fixed = item("Pin", size=64, box=(1440, 800, 240, 160))
    fixed["style"] += ";background-color:#0000ff;"
    fixed["locked"] = True
    show = folder / "Resize.show"
    show.write_text(json.dumps(["resize", dict(
        name="Resize checks", settings={"activeLayout": "main"},
        slides={"one": {"group": "Shapes", "items": [panel, fixed]}},
        layouts={"main": {"name": "Main", "slides": [{"id": "one"}]}}
    )]))
    return show


def pointer(win, start, delta, modifier=None, hold=None):
    info = subprocess.check_output(["xwininfo", "-id", win], text=True)
    ox, oy = [int(re.search(r"Absolute upper-left " + a + r":\s+(-?\d+)", info)[1])
              for a in ("X", "Y")]

    def move(step):
        xt.XTestFakeMotionEvent(display, 0, ox + start[0] + round(step * delta[0]),
                               oy + start[1] + round(step * delta[1]), 0)
        x.XFlush(display)
        time.sleep(.12)

    key = x.XKeysymToKeycode(display, x.XStringToKeysym(modifier.encode())) if modifier else None
    move(0)
    if key and modifier != "Alt_L":
        xt.XTestFakeKeyEvent(display, key, 1, 0)
    xt.XTestFakeButtonEvent(display, 1, 1, 0)
    # Start the pointer gesture before pressing Alt to avoid an X11 window move.
    if modifier == "Alt_L":
        xt.XTestFakeKeyEvent(display, key, 1, 0)
    try:
        move(.45)
        move(1)
        if hold:
            time.sleep(.2)
            hold()
    finally:
        xt.XTestFakeButtonEvent(display, 1, 0, 0)
        if key:
            xt.XTestFakeKeyEvent(display, key, 0, 0)
        x.XFlush(display)
        time.sleep(.25)


def run(binary, folder):
    show = fixture(folder)
    state = folder / "FreeShow-GPUI/session.json"

    def rows():
        if state.exists():
            for entry in json.loads(state.read_text())["shows"]:
                if entry["data"]["name"] == "Resize checks":
                    return entry["data"]["slides"]["one"]["items"]

    env = {**os.environ, "XDG_DATA_HOME": str(folder), "FREESHOW_FRAME_PROBE": "1"}
    with (OUT / "resize.log").open("wb") as log:
        process = subprocess.Popen([binary, show], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(rows)
            def thumbnail_loaded():
                shot = grab(desk, "resize-loaded").crop((275, 94, 456, 191))
                return sum(n for n, rgb in shot.getcolors(20000)
                           if rgb[1] > 220 and max(rgb[0], rgb[2]) < 35) > 300
            wait_for(thumbnail_loaded)
            click(desk, (354, 126))
            send("2")

            def canvas_ready():
                shot = grab(desk, "resize-original")
                return shot if all(marks(shot)) else None
            initial = wait_for(canvas_ready)
            green, locked = marks(initial)
            assert green and locked and abs(green[2] - green[0] - 157) < 3, (green, locked)
            left, top, right, bottom = green
            mx, my = center(green)
            mid = initial.width // 2

            def grip(name):
                gx = left + 5 if "w" in name else right - 5 if "e" in name else mx
                gy = top + 5 if "n" in name else bottom - 5 if "s" in name else my
                return gx, gy

            def measure(label, expected, tolerance=2):
                # Only synthetic green panel pixels may move. The blue
                # reference stays put, including after a drag exits the canvas.
                def current():
                    image = grab(desk, "resize-" + label)
                    actual, anchor = marks(image)
                    if not actual or anchor != locked:
                        return False
                    return image if all(abs(a - b - d) <= tolerance
                                        for a, b, d in zip(actual, green, expected)) else False
                try:
                    return wait_for(current)
                except RuntimeError as error:
                    last = marks(grab(desk, "resize-failure"))
                    raise AssertionError((label, green, expected, last)) from error

            def undo():
                send("Control_L+z")
                measure("undo", (0, 0, 0, 0), 0)

            def guide(case, x_pos, color, visible=True):
                # A busy software renderer can still show the intermediate
                # pointer position. Wait for the final geometry and guide
                # together, including the no-guide cases.
                def presented():
                    shot = grab(desk, "resize-" + case)
                    panel, pin = marks(shot)
                    # The amber line paints over the first column of the
                    # locked blue rectangle until the mouse is released.
                    visible_pin = (locked[0] + 1, *locked[1:]) if case == "sibling" else locked
                    if pin != visible_pin or not panel:
                        return False
                    if case == "sibling":
                        if abs(panel[2] - right - 120) > 1:
                            return False
                    elif abs(panel[0] - left - (76 if case == "bypass" else 80)) > 1:
                        return False
                    band = shot.crop((x_pos - 3, 138, x_pos + 4, 404))
                    pixels = sum(n for n, rgb in band.getcolors(5000)
                                 if all(abs(a - b) < 5 for a, b in zip(color, rgb)))
                    return pixels > 260 if visible else pixels == 0

                wait_for(presented)

            for handle in ("nw", "n", "ne", "e", "se", "s", "sw", "w"):
                dx = -20 if "w" in handle else 20 if "e" in handle else 0
                dy = -15 if "n" in handle else 15 if "s" in handle else 0
                pointer(desk, grip(handle), (dx, dy))
                measure(handle, (min(dx, 0), min(dy, 0), max(dx, 0), max(dy, 0)))
                undo()
            print("Verified all eight grips, anchored opposite edges and undo", flush=True)

            pointer(desk, grip("e"), (24, 0), "Shift_L")
            measure("proportional", (0, -7.5, 24, 7.5))
            undo()
            pointer(desk, grip("nw"), (-18, -10), "Control_L")
            measure("symmetric", (-18, -10, 18, 10))
            undo()
            pointer(desk, (mx, my), (13, 9), "Shift_L")
            measure("grid", (15, 10, 15, 10), 1)
            undo()
            pointer(desk, grip("w"), (-134, 0))
            measure("outside", (-80, 0, 0, 0))
            undo()

            cyan = (49, 229, 255)
            amber = (255, 212, 90)
            pointer(desk, (mx, my), (76, 0), hold=lambda: guide("center", mid, cyan))
            measure("centered", (80, 0, 80, 0), 1)
            guide("released", mid, cyan, False)
            undo()
            pointer(desk, (mx, my), (76, 0), "Alt_L",
                    hold=lambda: guide("bypass", mid, cyan, False))
            measure("free", (76, 0, 76, 0), 1)
            undo()

            pointer(desk, grip("se"), (31, 17), hold=lambda: send("Escape"))
            measure("cancelled", (0, 0, 0, 0))
            click(desk, (mx, my))
            pointer(desk, grip("e"), (115, 0),
                    hold=lambda: guide("sibling", locked[0], amber))
            measure("edge", (0, 0, 120, 0), 1)
            assert rows() == original, "Draft leaked into the saved show"
            click(desk, (initial.width - 320, initial.height - 60))
            wait_for(lambda: rows() != original)
            panel, anchor = rows()
            assert anchor == original[1] and panel["extension"] == {"kept": True}
            css = dict(entry.split(":", 1) for entry in panel["style"].split(";") if ":" in entry)
            assert float(css["width"].removesuffix("px")) == 1120, css
            measure("applied", (0, 0, 120, 0), 1)
            send("Control_L+z")
            wait_for(lambda: rows() == original)
            measure("project-undo", (0, 0, 0, 0), 0)
            close_window(desk)
            assert process.wait(timeout=15) == 0
            print("Guides, modifiers, cancellation, outside drag, save and undo verified", flush=True)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
