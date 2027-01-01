"""Check FreeShow clip and zoom percentages on a separate X11 audience output.

Run inside an isolated Xvfb session with FREESHOW_TEST_DISPLAY=$DISPLAY.
    /usr/bin/python3 scripts/crop.py OUTPUT_DIR target/debug/freeshow-gpui
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x

INK = "#111627"
COLORS = [
    ["#ffd27c", "#f98b80", "#d3559a", "#953ad1"],
    ["#fda84a", "#ee584d", "#b82e84", "#715cd5"],
    ["#5acc9c", "#1cbfb8", "#4079da", "#5a48ac"],
    ["#1a9385", "#07758b", "#2e4b96", "#342e70"],
]
# Each row lists the expected x and y indices of source patches. A dash
# denotes the unchanged dark slide background. No crop math is shared
# with the renderer under test.
CASES = [
    ("Original", None, "0123", "0123"),
    ("Clip sides", dict(type="clip", left=25, right=25), "-12-", "0123"),
    ("Zoom sides", dict(type="ppt", left=25, right=25), "1122", "0123"),
    ("Clip to center", dict(type="clip", left=25, right=25, bottom=25, top=25), "-12-", "-12-"),
    ("Zoom to center", dict(type="ppt", left=25, right=25, bottom=25, top=25), "1122", "1122"),
    ("Legacy crop + invert", dict(left="50", top=50), "2233", "2233"),
]


def card(index):
    return 96 + index % 3 * 608, 152 + index // 3 * 451


def fixture(folder):
    photo = folder / "palette.png"
    image = Image.new("RGB", (512, 320))
    for j, line in enumerate(COLORS):
        for i, shade in enumerate(line):
            image.paste(shade, (i * 128, j * 80, i * 128 + 128, j * 80 + 80))
    image.save(photo)
    slides = {}
    for blocked in [False, True]:
        name = "hidden" if blocked else "cropped"
        title = "Invalid crop · original hidden" if blocked else "Image crops"
        layers = [item(title, "#f7f9ff", 68, (80, 10, 1760, 118))]
        for n, (label, crop, _, _) in enumerate(CASES):
            left, top = card(n)
            if blocked and n:
                crop = dict(type="clip", left=80, right=40)
                label = "Invalid crop"
            layers.append(dict(type="media", src=str(photo), fit="fill", cropping=crop,
                               style=f"left:{left}px;top:{top}px;width:512px;height:320px;",
                               filter="invert(1)" if n == 5 else ""))
            layers.append(item(label, "#e1e7ff", 39, (left, top + 324, 512, 83)))
        slides[name] = dict(group=name, items=layers, settings=dict(color=INK))
    order = [dict(id=s, transition=dict(type="none")) for s in slides]
    show = dict(name="Image crops", slides=slides, settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Main", slides=order)))
    source = folder / "Images.show"
    source.write_text(json.dumps(["crop", show]), encoding="utf-8")
    return source


def check(pic, blocked):
    for n, (name, _, cols, rows) in enumerate(CASES):
        left, top = card(n)
        for j, row in enumerate(rows):
            for i, col in enumerate(cols):
                hidden = "-" in (row, col) or (blocked and n)
                color = INK if hidden else COLORS[int(row)][int(col)]
                want = bytes.fromhex(color[1:])
                if n == 5 and not hidden:
                    want = [255 - v for v in want]
                point = (round((left + 64 + i * 128) * pic.width / 1920),
                         round((top + 40 + j * 80) * pic.height / 1080))
                got = pic.getpixel(point)
                if any(abs(a - b) > 3 for a, b in zip(want, got)):
                    return f"{name} at {point} expected {tuple(want)}, got {got}"
    return None


def run(exe, folder):
    home = folder / "data"
    env = dict(os.environ, XDG_DATA_HOME=str(home), XDG_CONFIG_HOME=str(folder / "config"),
               LP_NUM_THREADS="2", FREESHOW_FRAME_PROBE="1")
    with (OUT / "crop.log").open("wb") as log:
        app = subprocess.Popen([exe, fixture(folder)], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (home / "FreeShow-GPUI/session.json").exists())
            time.sleep(.6)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            for blocked in [False, True]:
                name = "crop-hidden" if blocked else "crop"
                until = time.monotonic() + 16
                while error := check(grab(audience, name), blocked):
                    if time.monotonic() > until:
                        raise AssertionError(error)
                    time.sleep(.25)
                # A partially rendered frame must not pass the privacy case.
                if blocked:
                    time.sleep(.4)
                    assert not check(grab(audience, name), blocked)
                print(f"{name} verified 96 audience pixel patches", flush=True)
                if not blocked:
                    send("Right")
            close_window(desk)
            if app.wait(timeout=15):
                raise RuntimeError("Operator did not exit cleanly")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(), Path(folder))
