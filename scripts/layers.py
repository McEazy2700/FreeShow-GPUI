"""Exercise the native Layers list and real text focus on a private Xvfb."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from PIL import Image

from panes import drag
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x, xt


def double_click(win, point):
    info = subprocess.check_output(["xwininfo", "-id", win], text=True)
    ox, oy = [int(re.search(r"Absolute upper-left " + a + r":\s+(-?\d+)", info)[1])
              for a in ("X", "Y")]
    xt.XTestFakeMotionEvent(display, 0, ox + point[0], oy + point[1], 0)
    x.XFlush(display)
    time.sleep(.15)
    for _ in range(2):
        xt.XTestFakeButtonEvent(display, 1, 1, 0)
        xt.XTestFakeButtonEvent(display, 1, 0, 0)
        x.XFlush(display)
        time.sleep(.065)
    time.sleep(.5)


def fixture(folder):
    path = folder / "Layers.show"
    tile = folder / "Ocean.png"
    Image.new("RGB", (160, 160), (5, 15, 250)).save(tile)
    back = item("Covered", size=100, box=(320, 180, 720, 720))
    back["style"] += ";background-color:#00ff00;"
    back.update(id="same", extension={"keep": 8})
    hidden = dict(item("Private"), hidden=True, id="hidden")
    front = dict(type="media", id="same", src=str(tile),
                 style="left:320px;top:180px;width:720px;height:720px;")
    locked = dict(item("Anchor", box=(1170, 420, 520, 240)), locked=True, id="fixed")
    doc = dict(name="Layer check", settings={"activeLayout": "a"},
               layouts={"a": {"slides": [{"id": "one"}]}},
               slides={"one": {"group": "Stack", "items": [back, hidden, front, locked]}})
    path.write_text(json.dumps(["stack", doc]))
    return path


def exercise(binary, folder):
    show = fixture(folder)
    state = folder / "FreeShow-GPUI/session.json"

    def rows():
        if state.exists():
            for entry in json.loads(state.read_text())["shows"]:
                if entry["data"]["name"] == "Layer check":
                    return entry["data"]["slides"]["one"]["items"]

    env = {**os.environ, "XDG_DATA_HOME": str(folder), "FREESHOW_FRAME_PROBE": "1"}
    with (OUT / "layers.log").open("wb") as log:
        app = subprocess.Popen([binary, show], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(rows)
            time.sleep(1)
            click(desk, (354, 126))
            send("2")
            time.sleep(1)
            start = grab(desk, "layers-initial")
            width, height = start.size
            side = round(min(310, max(200, width * .193)))
            # Right preview, navigation, Clear controls and the tab header.
            top = round(side * 9 / 16) + 80 + 3 * 30 + 38
            column = width - side // 2
            click(desk, (width - 87, top - 19))
            grab(desk, "layers-list")
            canvas_x = width // 2 - 160
            canvas_y = 181

            def count(name):
                frame = grab(desk, name)
                # Reordering the draft must leave the on-air thumbnail blue.
                live = frame.getpixel((width - side + 70, 130))
                assert live[0] < 35 and live[1] < 60 and live[2] > 220, (name, live)
                crop = frame.crop((canvas_x - 8, canvas_y - 4, canvas_x + 185, canvas_y + 184))
                colors = crop.getcolors(50000)
                green = sum(n for n, (r, g, b) in colors if r < 35 and g > 220 and b < 60)
                blue = sum(n for n, (r, g, b) in colors if r < 35 and b > 220 and g < 60)
                return green, blue

            # Row order from the top is locked, image, hidden, text.
            click(desk, (column, top + 63))
            click(desk, (column, top + 147))
            green, blue = count("layers-covered")
            assert green < 75 and blue > 28500, (green, blue)
            send("Control_L+Left")
            # The previous frame may still be visible while rendering.
            # Compare both colors on the same frame before sending Undo.
            def nudged():
                edge, cover = count("layers-nudged")
                return edge > green + 90 and abs(cover - blue) < 500
            wait_for(nudged)
            send("Control_L+z")
            wait_for(lambda: count("layers-draft-undone")[0] < 75)
            drag(desk, (column, top + 147), (column, top + 50))
            def in_front():
                front, behind = count("layers-reordered")
                return front > 27000 and behind < 75
            wait_for(in_front)
            reordered = [original[i] for i in (2, 1, 0, 3)]
            wait_for(lambda: rows() == reordered)
            send("Control_L+z")
            wait_for(lambda: rows() == original)
            wait_for(lambda: count("layers-undo")[1] > 28500)
            send("Control_L+y")
            wait_for(lambda: rows() == reordered)
            wait_for(in_front)
            double_click(desk, (canvas_x + 90, canvas_y + 90))
            send("End")
            send("v")
            grab(desk, "layers-text")
            click(desk, (width - side - 75, height - 60))
            time.sleep(.6)
            assert count("layers-applied")[0] > 27000

            def text_saved():
                after = rows()
                value = "".join(r["value"] for r in after[2]["lines"][0]["text"])
                return after if value == "Coveredv" else None

            after = wait_for(text_saved)
            assert all(after[i] == reordered[i] for i in (0, 1, 3))
            assert after[2]["extension"] == {"keep": 8}
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print("Covered layer selection, drag, undo/redo and double-click text verified", flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[2]).resolve(), Path(tmp))
