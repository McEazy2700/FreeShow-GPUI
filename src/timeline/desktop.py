"""Native timeline rehearsal on private 1600x900 Xvfb. Synthetic data only."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from PIL import ImageChops
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from resize import pointer
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x, xt


def fixture(folder):
    # Exercise the ordinary configurable shortcut path without relying on a
    # particular drawer height or button label in Functions.
    def chord(key, primary=True):
        return [dict(key=key, primary=primary, alt=False, shift=False)]

    home = folder / "FreeShow-GPUI"
    home.mkdir()
    shortcuts = dict(preset="FreeShow", bindings=dict(
        timeline=chord("j"), first=chord("home", False), undo=chord("z"), audience=chord("o")))
    (home / "shortcuts.json").write_text(json.dumps(shortcuts))
    block = item("", box=(580, 430, 760, 220))
    block["style"] += ";background-color:#00ff00;"

    def key(n, at, key, value):
        return dict(id=f"frame{n}", type="style", name=key, time=at,
                    data=dict(key=key, type="item", indexes=[0], value=value),
                    easing=dict(x1=.58, y1=1, x2=.42, y2=0, extra=n))

    timeline = dict(actions=[
        key(0, 0, "rotate", 0), key(1, 0, "opacity", 1),
        key(2, 1500, "rotate", 90), key(3, 1500, "opacity", .5)])
    slide = dict(group="Geometry", settings=dict(color="#000000"),
                 items=[block], timeline=timeline)
    show = dict(name="Timeline rehearsal", slides=dict(a=slide),
                settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Standard", slides=[dict(id="a")])))
    path = folder / "timeline.fsproject"
    path.write_text(json.dumps(dict(name="Shapes", shows=[dict(key="shape", data=show)])))
    return path


def body(frame):
    side = round(frame.width * .193)
    return frame.crop((side+5, 80, frame.width-side-5, frame.height-43))


def greens(frame, bright):
    r, g, b = frame.split()
    low, high = (225, 255) if bright else (95, 210)
    green = g.point(lambda v: 255 if low <= v <= high else 0)
    black = ImageChops.lighter(r, b).point(lambda v: 255 if v < 25 else 0)
    return ImageChops.darker(black, green).getbbox()


def panel(frame, bright, tall):
    rect = greens(frame, bright)
    if not rect:
        return False
    x1, y1, x2, y2 = rect
    w, h = x2-x1, y2-y1
    return min(w, h) >= 20 and (h > 2.9*w if tall else w > 2.9*h)


def location(win):
    info = subprocess.check_output(["xwininfo", "-id", win], text=True)
    ox, oy = [int(re.search(r"Absolute upper-left " + a + r":\s+(-?\d+)", info)[1])
              for a in ("X", "Y")]
    return ox, oy


def move(win, pt):
    ox, oy = location(win)
    xt.XTestFakeMotionEvent(display, 0, ox+pt[0], oy+pt[1], 0)
    x.XFlush(display)
    time.sleep(.15)


def bottom(desk):
    move(desk, (300, 393))
    for _ in range(19):
        xt.XTestFakeButtonEvent(display, 5, 1, 0)
        xt.XTestFakeButtonEvent(display, 5, 0, 0)
    x.XFlush(display)
    time.sleep(.65)
    move(desk, (77, 60))


def pin(frame, ink=(255, 207, 81)):
    # Round handle on the GPUI cubic. Ignore the gold playhead
    # and the text label by requiring a solid 5 x 5 interior.
    start = round(frame.width * .193) + 10
    pix = frame.load()
    for y in range(100, frame.height-50):
        for xpos in range(start, start+465):
            if pix[xpos, y] == ink and all(
                pix[xpos+a, y+b] == ink for a, b in [(4,0),(0,4),(4,4)]):
                return xpos+2, y+2


def run(app, folder):
    source = fixture(folder)
    state = folder / "FreeShow-GPUI/session.json"

    def actions():
        if state.exists():
            for entry in json.loads(state.read_text())["shows"]:
                if entry["key"] == "shape":
                    return entry["data"]["slides"]["a"]["timeline"]["actions"]

    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
    with (OUT / "timeline-rehearsal.log").open("wb") as log:
        process = subprocess.Popen([app, source], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(actions)
            time.sleep(.7)

            def focus():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.25)

            def audience(tag):
                send("Control_L+o")
                live = wait_for(lambda: window("FreeShow • Output"))

                prior = None

                def snapshot():
                    nonlocal prior
                    pic = grab(live, tag)
                    if not panel(pic, False, True):
                        prior = None
                        return None
                    # Avoid accepting a near-terminal frame before motion settles.
                    pixels = pic.tobytes()
                    if prior == pixels:
                        return pic
                    prior = pixels

                image = wait_for(snapshot)
                focus()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))
                focus()
                return image.tobytes()

            focus()
            send("Home")
            program = audience("timeline-program")
            send("Control_L+j")
            time.sleep(.7)
            initial = grab(desk, "timeline-show")
            # import(1) excludes invisible pixels of a partially off-screen
            # X11 frame. XTest gestures are relative to the full window.
            ox, oy = location(desk)
            dx, dy = max(0, -ox), max(0, -oy)
            width, height = initial.width+dx, initial.height+dy
            left = int(.193*width)
            click(desk, (left+160, 105))
            wait_for(lambda: panel(body(grab(desk, "timeline-slide")), True, False))
            # Tick 1 on the default 30-second ruler is 1.5 seconds.
            step = (width-2*left-126)/20
            click(desk, (left+98+round(1.5*step), 178))
            wait_for(lambda: panel(body(grab(desk, "timeline-seek")), False, True))
            click(desk, (left+112, 178))
            wait_for(lambda: panel(body(grab(desk, "timeline-rewind")), True, False))
            assert audience("timeline-unchanged") == program
            bottom(desk)
            def at_events():
                frame = grab(desk, "timeline-events")
                block = greens(frame, True)
                return block and abs(block[1] - (frame.height-355)) < 6

            wait_for(at_events)
            click(desk, (width-left-232, height-171))
            bottom(desk)

            def curve():
                frame = grab(desk, "timeline-curve")
                first = pin(frame)
                last = pin(frame, (112, 206, 255))
                if first and last:
                    # Wait for the second scroll to finish. A large frame can
                    # arrive late on the shared software renderer.
                    if first[1] > frame.height-370:
                        bottom(desk)
                        return None
                    # A collapsed canvas paints both pins on the same line.
                    assert 33 <= first[1]-last[1] <= 41, (first, last)
                    return first

            previous = wait_for(curve)
            pointer(desk, (previous[0]+dx, previous[1]+dy), (36, -25))

            def moved():
                pos = pin(grab(desk, "timeline-moved"))
                return pos and pos[0] >= previous[0]+29 and pos[1] <= previous[1]-18

            wait_for(moved)
            click(desk, (left+175, height-272))

            def changed():
                saved = actions()
                return saved if saved and saved[0]["easing"]["y2"] > .25 else None

            updated = wait_for(changed)
            assert updated[1:] == original[1:]
            assert updated[0]["easing"]["extra"] == 0
            assert updated[0]["easing"]["x1"] == original[0]["easing"]["x1"]
            send("Control_L+z")
            wait_for(lambda: actions() == original)
            close_window(desk)
            assert process.wait(timeout=15) == 0
            print("Timeline rotation and opacity, isolated seek preview, curve drag, apply and undo passed")
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as private:
        run(Path(sys.argv[2]).resolve(), Path(private))
