"""Exercise the real slide and project context menus on isolated Xvfb."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x, xt


def right_click(desk, point):
    info = subprocess.check_output(["xwininfo", "-id", desk], text=True)
    delta = [int(re.search(r"Absolute upper-left " + axis + r":\s+(-?\d+)", info)[1])
             for axis in ("X", "Y")]
    xt.XTestFakeMotionEvent(display, 0, point[0]+delta[0], point[1]+delta[1], 0)
    x.XFlush(display)
    time.sleep(.22)
    xt.XTestFakeButtonEvent(display, 3, 1, 0)
    xt.XTestFakeButtonEvent(display, 3, 0, 0)
    x.XFlush(display)
    time.sleep(.45)


def run(binary, folder):
    project = folder / "menu.fsproject"
    fixture(project)
    data = json.loads(project.read_text())
    second = json.loads(json.dumps(data["shows"][0]))
    second["key"] = "other"
    second["data"]["name"] = "Evening meeting"
    data["shows"].append(second)
    project.write_text(json.dumps(data))
    state = folder / "FreeShow-GPUI/session.json"

    def saved():
        return json.loads(state.read_text()) if state.exists() else {}

    def first():
        shows = saved().get("shows")
        return shows[0]["data"] if shows and shows[0]["key"] == "meeting" else None

    def disabled():
        return [i for i, entry in enumerate(first()["layouts"]["main"]["slides"])
                if entry.get("disabled")]

    with (OUT / "context-menu.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
                   FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def lookup(name):
                try:
                    return window(name)
                except subprocess.CalledProcessError:
                    return None

            desk = wait_for(lambda: lookup("FreeShow GPUI - Frame ready"))
            original = wait_for(first)
            time.sleep(1)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            time.sleep(.65)
            def live_preview(pic):
                return pic.getpixel((pic.width-30, 94)) == (23, 51, 89)

            def operator_ready():
                pic = grab(desk, "context-initial")
                return pic if live_preview(pic) else None

            initial = wait_for(operator_ready)
            side = round(min(310, max(200, initial.width*.193)))
            column = (initial.width-2*side-8)//4
            target = (side+4+column+column//2, 280)
            other = (target[0]+column, 140)
            row = (134, 156)

            def visible(point, name, expected=True):
                def ready():
                    pic = grab(desk, name)
                    left, top = point
                    # The raised menu's top border is distinct from grid accents.
                    # xfwm4 can place the client up to 12 px off-screen
                    # before decorations settle. ImageMagick clips that margin.
                    colors = pic.crop((left+10, top-17, left+245, top+3)).getcolors(5000)
                    edge = sum(n for n, color in colors if color == (83, 96, 121))
                    return (edge > 180) == expected and live_preview(pic)
                wait_for(ready)

            def choose(point, index):
                click(desk, (point[0]+105, point[1]+47+31*index))

            right_click(desk, target)
            visible(target, "context-slide")
            click(desk, other)
            visible(target, "context-dismissed", False)
            # Right-clicking, dismissing over a slide and pressing Escape
            # must leave the live preview unchanged.
            right_click(desk, target)
            visible(target, "context-keyboard")
            send("Escape")
            visible(target, "context-escaped", False)
            right_click(desk, target)
            visible(target, "context-menu")
            choose(target, 5)  # Disable only the second Reading occurrence.
            wait_for(lambda: disabled() == [5])
            send("Control_L+z")
            wait_for(lambda: first() == original)
            print("Verified right-click, outside dismissal, Escape and per-occurrence editing", flush=True)

            click(desk, (target[0], 140), ["Control_L"])
            click(desk, other, ["Control_L"])
            right_click(desk, other)
            visible(other, "context-selection")
            choose(other, 2)  # Disable both checked slides.
            wait_for(lambda: disabled() == [1, 2])
            send("Control_L+z")
            wait_for(lambda: first() == original)

            right_click(desk, row)
            visible(row, "context-project")
            choose(row, 4)  # Mark the other project show played.
            wait_for(lambda: saved().get("interchange_data", {}).get("entries", {})
                     .get("other", {}).get("entry", {}).get("played"))
            right_click(desk, row)
            visible(row, "context-played")
            send("Down")
            send("Down")
            send("Return")
            time.sleep(.7)
            grab(desk, "context-rename")
            send("Control_L+a")
            for k in "vespers":
                send(k)
            send("Return")
            wait_for(lambda: saved()["shows"][1]["data"]["name"] == "vespers")
            assert first() == original
            print("Verified bulk edit, undo, project played marker and keyboard rename", flush=True)

            # Use the actual audience window and verify the entire field
            # surrounding the central title, independent of font rasterization.
            send("Control_L+o")
            audience = wait_for(lambda: lookup("FreeShow • Output"))

            def held():
                pic = grab(audience, "context-held")
                colors = pic.getcolors(65536)
                return (sum(n for n, c in colors if c == (23, 51, 89)) > pic.width*pic.height*.94
                        and sum(n for n, c in colors if min(c) > 232) > 300)
            wait_for(held)
            print("Verified the original live frame is still on screen", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
