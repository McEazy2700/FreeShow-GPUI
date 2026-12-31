"""Measure filtered still and moving BGRA backgrounds on an isolated X11 output.

Usage under Xvfb with FREESHOW_TEST_DISPLAY=$DISPLAY and a window manager:
    /usr/bin/python3 scripts/filters.py OUTPUT_DIR target/debug/freeshow-gpui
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
from visual import OUT, ROOT, display, grab, item, send, wait_for, window, x

ORIGINAL = ((40, 80, 180), (240, 60, 10))


def fixture(folder):
    photo = folder / "Swatches.png"
    pic = Image.new("RGB", (320, 180), ORIGINAL[0])
    pic.paste(ORIGINAL[1], (160, 0, 320, 180))
    pic.save(photo)
    show = folder / "Filters.show"
    media = {
        "picture": dict(path=str(photo)),
        "negative": dict(path=str(photo), filters="invert(1)"),
        "movie": dict(path=str(ROOT / "tests/fixtures/motion.mp4"), loop=True, muted=True),
    }
    slides = {}
    order = []
    for name, background, effect in [
        ("Identity", "picture", None),
        ("Dim", None, "brightness(50%)"),
        ("Mono", None, "grayscale(100%)"),
        ("Double", "negative", "brightness(0.5)"),
        ("Photo", "picture", None),
        ("Graded film", "movie", "grayscale(1) brightness(50%)"),
        ("Natural film", None, None),
    ]:
        options = dict(id=name, transition=dict(type="none"), mediaTransition=dict(type="none"))
        if background:
            options["background"] = background
        if effect:
            options["filter"] = effect
        order.append(options)
        layers = [item(name, "#ffffff", 88, (60, 440, 1800, 190))]
        if name == "Photo":
            layers.append(dict(type="media", src=str(photo), filter="invert(1)",
                               style="left:480px;top:90px;width:960px;height:540px;"))
        slides[name] = dict(group=name, items=layers)
    data = dict(name="Color adjustment tests", settings=dict(activeLayout="layout"),
                slides=slides, layouts=dict(layout=dict(name="Main", slides=order)), media=media)
    show.write_text(json.dumps(["color", data]), encoding="utf-8")
    return show


def colors(operation):
    return [tuple(operation(v) for v in sample) for sample in ORIGINAL]


def check_still(pic, expected, inset):
    def sample(xp, yp, color):
        p = pic.getpixel((round(pic.width*xp), round(pic.height*yp)))
        return max(abs(c-d) for c, d in zip(p, color)) <= 2
    for x_pos, target in zip((.13, .87), expected):
        if not all(sample(x_pos, y, target) for y in (.11, .42, .78, .90)):
            return False
    if inset:
        return all(sample(x, .20, target)
                   for x, target in zip((.36, .64), colors(lambda v: 255-v)))
    # The title's white text must not be tinted with the background.
    center = pic.crop((0, int(pic.height*.4), pic.width, int(pic.height*.6)))
    return min(peak for _, peak in center.getextrema()) > 245


def check_movie(pic, mono):
    # Sample away from title text. Require real bars of several levels,
    # ruling out stale stills, an empty background or a decoder error.
    area = pic.crop((0, 0, pic.width, pic.height//3)).resize((96, 18))
    data = list(area.get_flattened_data() if hasattr(area, "get_flattened_data") else area.getdata())
    if mono:
        levels = set(max(p) for p in data)
        return (len(levels) >= 6 and 93 <= max(levels) <= 131
                and all(max(p)-min(p) < 3 for p in data))
    return sum(r > 180 and g < 120 and b < 120 for r, g, b in data) > 24


def run(app_path, folder):
    show = fixture(folder)
    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
               LP_NUM_THREADS="2", FREESHOW_FRAME_PROBE="1")
    with (OUT / "process.log").open("wb") as log:
        app = subprocess.Popen([app_path, show], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())
            time.sleep(1)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))

            def capture(name, check):
                pic = grab(audience, "filters-" + name)
                return pic if check(pic) else None

            mono = [3*(round(.2126*r+.7152*g+.0722*b),) for r, g, b in ORIGINAL]
            for name, expected in [
                ("identity", ORIGINAL), ("brightness", colors(lambda v: v//2)), ("grayscale", mono),
                ("combined", colors(lambda v: (256-v)//2)), ("item", ORIGINAL),
            ]:
                wait_for(lambda: capture(name, lambda p: check_still(p, expected, name == "item")))
                print("Verified", name, flush=True)
                send("Right")
            for mono, name in [(True, "movie-graded"), (False, "movie-original")]:
                first = wait_for(lambda: capture(name, lambda p: check_movie(p, mono)))
                wait_for(lambda: capture(name+"-next",
                                         lambda p: check_movie(p, mono) and p.tobytes() != first.tobytes()))
                print("Verified moving frames", name, flush=True)
                if mono:
                    send("Right")
            close_window(desk)
            if app.wait(timeout=15):
                raise RuntimeError("Operator exited abnormally")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(), Path(folder))
