"""Static item rotation in a native audience and editor on isolated Xvfb."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops
from position import marks, center
from resize import pointer
from selection import click
from startup import close_window
from visual import OUT, grab, item, send, wait_for, window


def fixture(folder):
    pattern = folder / "quadrants.png"
    tile = Image.new("RGB", (420, 240))
    for i, color in enumerate(("#ff0000", "#ffff00", "#ff00ff", "#00ffff")):
        x, y = i % 2 * 210, i // 2 * 120
        tile.paste(color, (x, y, x + 210, y + 120))
    tile.save(pattern)
    blue = item("", box=(260, 630, 180, 180))
    blue["style"] += ";background:#0000ff;"
    green = item("", box=(170, 450, 700, 180))
    green["style"] += ";background:#00ff00;transform:rotate(45deg);"
    upright = item("F", size=240, box=(905, 610, 330, 330))
    turned = item("F", size=240, box=(905, 120, 330, 330))
    turned["style"] += ";transform:rotate(90deg);"
    corner = item("", box=(1700, 100, 360, 240))
    corner["style"] += (";background:#ff8800;clip-path:polygon(0% 0%,100% 0%,0% 100%);"
                         "transform-origin:top left;transform:rotate(90deg);")
    photo = dict(type="media", src=str(pattern), fit="fill",
                 style="left:1350px;top:640px;width:420px;height:240px;rotate:-0.25turn;")
    show = folder / "Rotation.show"
    show.write_text(json.dumps(["rotation", dict(
        name="Rotation", settings={"activeLayout": "main"},
        slides={"one": {"group": "Turn", "items": [blue, green, upright, turned, corner, photo]}},
        layouts={"main": {"name": "Main", "slides": [{"id": "one"}]}}
    )]))
    return show


def check(frame):
    # Verify actual paint, including off-center rotation and the four
    # distinct image quadrants. The old unrotated corners stay black.
    scale = min(frame.width / 1920, frame.height / 1080)

    def point(x, y):
        return round(frame.width / 2 + (x - 960) * scale), round(frame.height / 2 + (y - 540) * scale)

    for x, y, color in (
            (350, 720, (0, 0, 255)),
            (320, 340, (0, 255, 0)), (720, 740, (0, 255, 0)), (210, 540, (0, 0, 0)),
            (1660, 180, (255, 136, 0)), (1490, 430, (0, 0, 0)), (1830, 150, (0, 0, 0)),
            (1500, 655, (255, 255, 0)), (1620, 655, (0, 255, 255)),
            (1500, 865, (255, 0, 0)), (1620, 865, (255, 0, 255))):
        value = frame.getpixel(point(x, y))
        if max(abs(a - b) for a, b in zip(value, color)) > 52:
            return False

    def glyph(y):
        area = frame.crop(point(895, y - 175) + point(1245, y + 175))
        mask = area.convert("L").point(lambda x: 255 if x >= 160 else 0)
        box = mask.getbbox()
        if not box or min(box[2] - box[0], box[3] - box[1]) < 50 * scale:
            return None
        return mask.crop(box).resize((80, 80))

    normal, rotated = glyph(775), glyph(285)
    if normal is None or rotated is None:
        return False
    # Compare the actual glyph silhouette. Text rendered upright inside
    # a rotated rectangle, or a mirrored glyph, must fail this test.
    def similarity(lhs, rhs):
        shared = ImageChops.darker(lhs, rhs).histogram()
        union = ImageChops.lighter(lhs, rhs).histogram()
        energy = lambda hist: sum(i * n for i, n in enumerate(hist))
        return energy(shared) / max(1, energy(union))

    score = similarity(normal.transpose(Image.Transpose.ROTATE_270), rotated)
    upright = similarity(normal, rotated)
    print("Quarter-turn F overlap", round(score, 3), "upright", round(upright, 3), flush=True)
    return score > .60 and score > upright + .2


def run(binary, folder):
    env = {**os.environ, "XDG_DATA_HOME": str(folder), "FREESHOW_FRAME_PROBE": "1"}
    state = folder / "FreeShow-GPUI/session.json"

    def rows():
        if state.exists():
            for entry in json.loads(state.read_text())["shows"]:
                if entry["data"]["name"] == "Rotation":
                    return entry["data"]["slides"]["one"]["items"]

    with (OUT / "rotation.log").open("wb") as log:
        proc = subprocess.Popen([binary, fixture(folder)], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(rows)
            time.sleep(1)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            wait_for(lambda: "IsViewable" in subprocess.check_output(
                ["xwininfo", "-id", audience], text=True))
            wait_for(lambda: check(grab(audience, "rotation-program")))
            send("Control_L+o")
            wait_for(lambda: not window("FreeShow • Output"))
            click(desk, (354, 126))
            send("2")

            def canvas():
                frame = grab(desk, "rotation-edit")
                green, blue = marks(frame)
                if green and blue and abs(green[2] - green[0] - 154) < 5:
                    return frame, green, blue

            frame, green, blue = wait_for(canvas)
            # Select a point on the green diagonal outside its source box.
            gx, gy = center(green)
            pointer(desk, (gx + 44, gy + 44), (20, 0))
            click(desk, (frame.width - 320, frame.height - 60))
            wait_for(lambda: rows() != original)
            moved = rows()
            assert moved[0] == original[0] and moved[2:] == original[2:]
            assert "rotate(45deg)" in moved[1]["style"]
            send("Control_L+z")
            wait_for(lambda: rows() == original)
            time.sleep(.6)
            # Blue lies inside the axis-aligned bounds of the top green
            # item. A press in this empty corner should reach the blue item.
            pointer(desk, center(blue), (20, 0), "Alt_L")
            click(desk, (frame.width - 320, frame.height - 60))
            wait_for(lambda: rows() != original)
            assert rows()[1:] == original[1:]
            grab(desk, "rotation-underneath")
            close_window(desk)
            assert proc.wait(timeout=15) == 0
            print("Rotated glyphs, polygon, image, paint bounds, inverse selection and undo verified")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
