"""Exercise turned still crops on disposable native program and edit windows.

Run on isolated Xvfb with FREESHOW_TEST_DISPLAY set to the test DISPLAY.
python3 src/rotation/desktop.py OUTPUT_DIR target/debug/freeshow-gpui
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from position import center, marks
from resize import pointer
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x


def fixture(folder):
    clip = folder / "clip.png"
    zoom = folder / "zoom.png"
    # Magenta is present in the sources, but behind the clips. No portion
    # should be exposed, not even while the two variants compete for cache.
    image = Image.new("RGB", (400, 200), "magenta")
    image.paste("#00ff00", (200, 0, 400, 200))
    image.save(clip)
    image = Image.new("RGB", (400, 200), "magenta")
    for left, top, bottom in [(0, "#ffff00", "#ff0000"), (300, "#ff8000", "#ffffff")]:
        image.paste(top, (left, 0, left + 100, 100))
        image.paste(bottom, (left, 100, left + 100, 200))
    image.save(zoom)
    blue = item("", box=(460, 145, 240, 170))
    blue["style"] += ";background:#0000ff;"
    clipped = dict(type="media", src=str(clip), fit="fill", cropping=dict(type="clip", left=50),
                   style="left:180px;top:200px;width:800px;height:400px;transform:rotate(90deg);")

    def opposite(left, crop):
        return dict(type="media", src=str(zoom), fit="fill", cropping=crop,
                    style=f"left:{left}px;top:730px;width:520px;height:320px;"
                          "transform-origin:top left;rotate:-90deg;")

    hidden = dict(type="media", src=str(clip), fit="fill", cropping=dict(type="clip", top=120),
                  style="left:1060px;top:845px;width:710px;height:120px;rotate:180deg;")
    layers = [blue, clipped, opposite(1070, dict(type="ppt", left=75)),
              opposite(1470, dict(type="ppt", right=75)), hidden]
    path = folder / "Crops.show"
    path.write_text(json.dumps(["crops", dict(
        name="Tilted crops", settings=dict(activeLayout="main"),
        slides=dict(one=dict(group="Crops", items=layers, settings=dict(color="#000000"))),
        layouts=dict(main=dict(name="Main", slides=[dict(id="one")]))
    )]))
    return path


def program(frame):
    scale = min(frame.width / 1920, frame.height / 1080)
    for x, y, color in [
        (580, 230, "0000ff"), (580, 350, "000000"),
        (400, 420, "00ff00"), (750, 770, "00ff00"),
        (340, 600, "000000"), (820, 600, "000000"), (580, 830, "000000"),
        (1150, 300, "ff8000"), (1300, 640, "ffffff"),
        (1550, 300, "ffff00"), (1710, 640, "ff0000"),
        (1200, 900, "000000"), (1610, 900, "000000")
    ]:
        p = (round(frame.width / 2 + (x - 960) * scale),
             round(frame.height / 2 + (y - 540) * scale))
        if max(abs(a - b) for a, b in zip(frame.getpixel(p), bytes.fromhex(color))) > 12:
            return False
    red, green, blue = frame.split()
    both = ImageChops.darker(red, blue).point(lambda value: 255 if value > 200 else 0)
    low = green.point(lambda value: 255 if value < 30 else 0)
    return ImageChops.darker(both, low).getbbox() is None


def run(exe, folder):
    home = folder / "data"
    state = home / "FreeShow-GPUI/session.json"
    env = dict(os.environ, XDG_DATA_HOME=str(home), XDG_CONFIG_HOME=str(folder / "config"),
               FREESHOW_FRAME_PROBE="1")

    def rows():
        if state.exists():
            for show in json.loads(state.read_text())["shows"]:
                if show["data"]["name"] == "Tilted crops":
                    return show["data"]["slides"]["one"]["items"]

    with (OUT / "rotated-crops.log").open("wb") as log:
        app = subprocess.Popen([exe, fixture(folder)], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(rows)
            time.sleep(.7)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            send("Home")
            send("Control_L+o")
            output = wait_for(lambda: window("FreeShow • Output"))
            wait_for(lambda: "IsViewable" in subprocess.check_output(
                ["xwininfo", "-id", output], text=True))
            wait_for(lambda: program(grab(output, "rotated-crops-program")))
            time.sleep(.4)
            assert program(grab(output, "rotated-crops-settled"))
            send("Control_L+o")
            wait_for(lambda: not window("FreeShow • Output"))
            click(desk, (354, 126))
            send("2")

            def canvas():
                frame = grab(desk, "rotated-crops-edit")
                green, blue = marks(frame)
                if green and blue and 95 <= green[2] - green[0] <= 103 and 95 <= green[3] - green[1] <= 103:
                    return frame, green, blue

            frame, green, blue = wait_for(canvas)
            apply = (frame.width - 320, frame.height - 60)
            # Move the photo by pressing in its lower quarter, below the
            # original authoring rectangle. Undo must restore the same crop.
            gx, gy = center(green)
            pointer(desk, (gx, gy + 26), (20, 0), "Alt_L")
            click(desk, apply)
            wait_for(lambda: rows() != original)
            edited = rows()
            assert edited[0] == original[0] and edited[2:] == original[2:]
            assert edited[1]["cropping"] == original[1]["cropping"]
            assert "rotate(90deg)" in edited[1]["style"]
            send("Control_L+z")
            wait_for(lambda: rows() == original)
            time.sleep(.6)
            # The omitted left half would have covered the blue rectangle.
            # A click there must select the underlying item only.
            pointer(desk, center(blue), (20, 0), "Alt_L")
            click(desk, apply)
            wait_for(lambda: rows() != original)
            assert rows()[1:] == original[1:]
            grab(desk, "rotated-crops-underneath")
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print("Rotated clip, opposite zoom crops, malformed crop, visible hits and undo verified")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
