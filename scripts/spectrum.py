"""Verify imported audio visualizers on real native output, with no microphone.

Run in the same isolated 16:9 Xvfb session as scripts/indicators.py:
    /usr/bin/python3 scripts/spectrum.py OUTPUT_DIR target/debug/freeshow-gpui
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from visual import OUT, display, grab, item, send, wait_for, window, x
from startup import close_window

# Design coordinates, palette, expected accent and normalized line bounds.
PANELS = (
    ("aurora", "ocean", 32, 32, "#7fe6ff", (0, .36, 1, .64)),
    ("horizon", "ember", 976, 32, "#ffbe82", (0, .61, 1, .73)),
    ("orbit", "violet", 32, 556, "#c2aeff", (.31, .26, .69, .78)),
    ("soft-spectrum", "forest", 976, 556, "#95edc5", (0, .83, 1, .92)),
)
WIDTH, HEIGHT = 912, 492
DARK = (5, 7, 13)
QUIET = (22, 31, 49)


def layer(kind, palette, x, y):
    return {
        "type": "visualizer",
        "visualizer": {"type": kind, "palette": palette, "padding": 8},
        "style": f"left:{x}px;top:{y}px;width:{WIDTH}px;height:{HEIGHT}px;",
        "lines": [],
    }


def fixture(path):
    panels = []
    for kind, palette, x, y, color, _ in PANELS:
        panels.append(layer(kind, palette, x, y))
        title = kind.replace("-", " ").capitalize()
        panels.append(item(title, "#f7f8ff", 46, (x + 38, y + 26, 650, 68), "left"))
        panels.append(item(palette.upper(), color, 24, (x + 38, y + 90, 380, 36), "left"))
    silent = [
        layer(kind, "ocean", x, y)
        for kind, x, y in (("bars", 32, 32), ("particles", 976, 32), ("kaleidoscope", 32, 556))
    ]
    silent.append(item("No input", "#ffffff", 52, (976, 556, WIDTH, HEIGHT)))
    slides = {
        "ambient": dict(group="Ambient", items=panels, settings=dict(color="#05070d")),
        "quiet": dict(group="Silence", items=silent, settings=dict(color="#161f31")),
    }
    order = [dict(id=k, transition=dict(type="none")) for k in slides]
    show = dict(name="Visualizer proof", slides=slides, settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Main", slides=order)))
    path.write_text(json.dumps(["visualizers", show]), encoding="utf-8")


def at(pic, x, y):
    return pic.getpixel((round(x * pic.width / 1920), round(y * pic.height / 1080)))


def bounds(pic, x, y):
    return tuple(round(k * scale) for k, scale in zip(
        (x, y, x + WIDTH, y + HEIGHT), (pic.width/1920, pic.height/1080)*2))


def accent(kind, r, g, b):
    if kind == "aurora":
        return g > 80 and g > r + 22 and b > r + 26
    if kind == "horizon":
        return r > 145 and r > g + 24 and g > b + 4
    if kind == "orbit":
        return b > 100 and b > r + 12 and b > g + 16
    return g > 100 and g > r + 18 and g > b + 6


def inspect(pic):
    # Gaps and all outer margins must retain the slide background, even when
    # a glow or a wave continues beyond its own CSS item rectangle.
    for x in (16, 960, 1904):
        for y in range(16, 1080, 48):
            if at(pic, x, y) != DARK:
                return False
    for y in (16, 540, 1064):
        for x in range(16, 1920, 48):
            if at(pic, x, y) != DARK:
                return False
    pixels = pic.load()
    report = {}
    for kind, _, x, y, _, extent in PANELS:
        left, top, right, bottom = bounds(pic, x, y)
        w, h = right - left, bottom - top
        x0, y0, x1, y1 = extent
        # Avoid captions. A dark gradient alone cannot pass this check.
        points = [(i/w, j/h) for j in range(round(h*.27), h-2)
                  for i in range(2, w-2) if accent(kind, *pixels[left+i, top+j])]
        if len(points) < w*.14:
            return False
        xs, ys = zip(*points)
        covered = sum(x0 <= u <= x1 and y0 <= v <= y1 for u, v in points)
        if covered < .85 * len(points):
            return False
        if max(xs)-min(xs) < .72*(x1-x0):
            return False
        if kind == "orbit" and (max(ys)-min(ys) < .36 or min(xs) < .24 or max(xs) > .76):
            return False
        report[kind] = len(points)
    return report


def motion(first, second):
    # Sample per-panel movement away from the title and palette text.
    if first.size != second.size or not inspect(second):
        return False
    moved = {}
    a, b = first.load(), second.load()
    for kind, _, x, y, *_ in PANELS:
        left, top, right, bottom = bounds(first, x, y)
        start = top + round((bottom-top)*.27)
        # The dim floating glows should not mask a frozen waveform.
        count = sum(accent(kind, *a[i, j]) != accent(kind, *b[i, j])
                    for j in range(start, bottom) for i in range(left, right))
        if count < 20:
            return False
        moved[kind] = count
    return moved


def quiet(pic):
    # The three signal-only graphics should leave every pixel unchanged.
    for _, _, x, y, *_ in PANELS[:3]:
        if pic.crop(bounds(pic, x, y)).getextrema() != tuple((v, v) for v in QUIET):
            return False
    # A visible caption distinguishes the quiet slide from an empty screen.
    return min(channel[1] for channel in pic.crop(bounds(pic, 976, 556)).getextrema()) > 225


def run(binary, tmp):
    path = tmp / "Visualizer.show"
    fixture(path)
    with (OUT / "spectrum.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(tmp), XDG_CONFIG_HOME=str(tmp / "config"))
        app = subprocess.Popen([binary, path], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(lambda: (tmp / "FreeShow-GPUI/session.json").exists())

            def ready():
                pic = grab(desk, "spectrum-operator")
                # The X11 title and imported session can appear before the
                # first GPUI frame when software shaders need compiling.
                logo = pic.crop((0, 20, 300, 80))
                data = logo.get_flattened_data() if hasattr(logo, "get_flattened_data") else logo.getdata()
                return sum(r > 175 and g < 85 and b > 75 for r, g, b in data) > 90

            wait_for(ready)
            time.sleep(.5)
            # Give the isolated operator focus after the window manager maps it.
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            time.sleep(.9)

            def capture():
                frame = grab(audience, "spectrum")
                return frame if inspect(frame) else None

            first = wait_for(capture)
            print("Accent pixels", inspect(first), flush=True)
            time.sleep(.7)
            changed = wait_for(lambda: motion(first, grab(audience, "spectrum-motion")))
            print("Moving samples", changed, flush=True)
            send("Right")
            wait_for(lambda: quiet(grab(audience, "spectrum-quiet")))
            print("Verified transparent bars, particles and kaleidoscope", flush=True)
            send("Left")
            wait_for(lambda: inspect(grab(audience, "spectrum-restored")))
            close_window(desk)
            if app.wait(timeout=15):
                raise RuntimeError("Operator exited abnormally")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
