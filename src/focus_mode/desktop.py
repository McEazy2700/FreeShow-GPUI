"""Whole-project Focus, lock and Ctrl+T regression. Private 1600x900 Xvfb only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from visual import OUT, display, grab, item, send, wait_for, window, x
from startup import close_window
from selection import click

BLUE = (26, 63, 117)
TEAL = (14, 101, 84)
PURPLE = (96, 53, 136)


def fixture(path):
    shows = []
    for key, name, color in [
        ("one", "Opening", BLUE),
        ("two", "Announcements", TEAL),
        ("three", "Closing", PURPLE),
    ]:
        slide = dict(group="Intro", settings=dict(color="#%02x%02x%02x" % color),
                     items=[item(name, size=120)], notes="Stage note " + name)
        layout = dict(name="Main", slides=[dict(id="a", transition=dict(type="none"))])
        if key == "one":
            layout["notes"] = "Wait for the room to settle."
        show = dict(name=name, slides=dict(a=slide), settings=dict(activeLayout="main"),
                    layouts=dict(main=layout))
        shows.append(dict(key=key, data=show))
    entries = {"one": {"before": [dict(type="section", name="Morning gathering",
                                       color="#de8044")]}}
    project = dict(name="Focus rehearsal", cols=4, shows=shows,
                   interchange_data=dict(entries=entries, manifest=dict(project={})))
    path.write_text(json.dumps(project), encoding="utf-8")


def center(pic):
    return pic.crop((int(pic.width * .2), 74, int(pic.width * .8), pic.height - 52))


def count(pic, color, wide=False):
    area = pic if wide else center(pic)
    return sum(n for n, c in area.getcolors(1500000) if c == color)


def locate(pic, color):
    # Sample a horizontal strip inside the leftmost card of the second show.
    for y in range(110, pic.height - 65, 4):
        for x0 in range(int(pic.width * .2), int(pic.width * .4), 8):
            if all(pic.getpixel((x0 + off, y)) == color for off in (0, 20, 40, 60)):
                return x0 + 30, y
    raise AssertionError("Second show missing")


def run(binary, folder):
    project = folder / "focus.fsproject"
    fixture(project)
    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"))
    with (OUT / "focus.log").open("wb") as log:
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())

            def activate():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.3)

            def audience(color, name):
                send("Control_L+o")
                live = wait_for(lambda: window("FreeShow • Output"))
                wait_for(lambda: grab(live, name).getpixel((18, 18)) == color)
                activate()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))
                activate()

            wait_for(lambda: count(grab(desk, "focus-before"), BLUE) > 2500)
            activate()
            send("Home")
            send("Control_L+Shift_L+f")

            def overview():
                pic = grab(desk, "focus-project")
                return pic if all(count(pic, c) > 2500 for c in [BLUE, TEAL]) else None

            first = wait_for(overview)
            assert first.size in {(1248, 748), (1260, 760)}
            point = locate(first, TEAL)
            send("l")
            click(desk, point)
            send("l")
            audience(BLUE, "focus-locked")
            click(desk, point)
            audience(TEAL, "focus-live")
            send("Control_L+t")
            wait_for(lambda: count(grab(desk, "focus-wide"), TEAL, wide=True) > 1.35 * count(first, TEAL))
            send("Control_L+Shift_L+f")

            def restored():
                pic = grab(desk, "focus-exit")
                return count(pic, TEAL) > 2500 and count(pic, BLUE) == 0

            wait_for(restored)
            audience(TEAL, "focus-preserved")
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print("Verified project Focus, output lock, cross-show take, Ctrl+T and exit")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
