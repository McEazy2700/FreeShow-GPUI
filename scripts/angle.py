"""Exercise the native angle controls and rotation grip on an isolated Xvfb."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from position import center, marks
from resize import pointer
from selection import click
from startup import close_window
from visual import OUT, grab, item, send, wait_for, window


def fixture(folder):
    one = item("Box", size=76, box=(420, 320, 640, 240))
    one["style"] += ";background:#00ff00;transform-origin:center center;"
    one["custom"] = {"preserve": True}
    two = item("Two", size=64, box=(1200, 400, 420, 180))
    two["style"] += ";background:#0000ff;"
    fixed = item("Lock", size=45, box=(120, 870, 280, 100))
    fixed["style"] += ";background:#ff0066;"
    fixed["locked"] = True
    show = folder / "Angles.show"
    show.write_text(json.dumps(["angles", dict(
        name="Angles", settings={"activeLayout": "main"},
        slides={"one": {"group": "Rotate", "items": [one, two, fixed]}},
        layouts={"main": {"name": "Main", "slides": [{"id": "one"}]}}
    )]))
    return show


def run(binary, folder):
    env = {**os.environ, "XDG_DATA_HOME": str(folder), "FREESHOW_FRAME_PROBE": "1"}
    state = folder / "FreeShow-GPUI/session.json"

    def rows():
        if state.exists():
            for entry in json.loads(state.read_text())["shows"]:
                if entry["data"]["name"] == "Angles":
                    return entry["data"]["slides"]["one"]["items"]

    def angle(row):
        m = re.search(r"transform:\s*rotate\(([-.0-9]+)deg\)", row["style"])
        return m and float(m.group(1))

    with (OUT / "angle.log").open("wb") as log:
        proc = subprocess.Popen([binary, fixture(folder)], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            original = wait_for(rows)
            time.sleep(1)
            click(desk, (354, 126))
            send("2")

            def measure(name, expected):
                def shot():
                    frame = grab(desk, "angle-" + name)
                    green, blue = marks(frame)
                    if green and blue:
                        w, h = green[2] - green[0], green[3] - green[1]
                        if abs(w - expected[0]) < 5 and abs(h - expected[1]) < 5:
                            return frame, green, blue
                return wait_for(shot)

            frame, green, blue = measure("ready", (158, 58))
            gx, gy = center(green)
            amber = [(x, y) for x in range(gx - 12, gx + 13)
                     for y in range(green[1] - 28, green[1] - 3)
                     if all(abs(a - b) < 8 for a, b in zip(frame.getpixel((x, y)), (255, 153, 51)))]
            assert len(amber) >= 60, "Rotation handle not visible"
            hx, hy = [round(sum(axis) / len(axis)) for axis in zip(*amber)]
            pointer(desk, (hx, hy), (gx + 95 - hx, gy - hy))
            measure("snapped", (58, 158))
            send("Control_L+z")
            measure("undo", (158, 58))
            send("Control_L+y")
            measure("redo", (58, 158))

            def typed(keys):
                side = round(min(310, max(200, frame.width * .193)))
                click(desk, (frame.width - side - 120, gy + 183))
                send("Control_L+a")
                for key in keys:
                    send(key)
                send("Return")

            typed(["minus", "4", "5"])
            measure("typed", (155, 155))
            assert rows() == original, "Draft turn updated the project before Apply"
            apply = (frame.width - 320, frame.height - 60)
            click(desk, apply)
            wait_for(lambda: angle(rows()[0]) == 315)
            after = rows()
            assert after[1:] == original[1:]
            assert "transform-origin:center center;" in after[0]["style"]
            assert after[0]["custom"] == original[0]["custom"]

            # In a mixed selection, absolute entry sets both angles without
            # rearranging the slide. Undo must restore the original angles.
            click(desk, (gx, gy))
            click(desk, center(blue), ("Control_L",))
            typed(["3", "0"])
            time.sleep(.6)
            grab(desk, "angle-group")
            click(desk, apply)
            wait_for(lambda: [angle(r) for r in rows()[:2]] == [30, 30])
            assert rows()[2] == original[2]
            send("Control_L+z")
            wait_for(lambda: rows() == after)
            grab(desk, "angle-restored")
            close_window(desk)
            assert proc.wait(timeout=15) == 0
            print("Rotation grip, snap, typed angles, group apply, protection and undo verified")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
