"""Check actual GPUI flag hit targets without ever sending the edited slide live."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x


def run(binary, folder):
    project = folder / "flags.fsproject"
    fixture(project)
    source = json.loads(project.read_text())
    slide = source["shows"][0]["data"]["layouts"]["main"]["slides"][1]
    slide.update(nextTimer=125, end=True)
    project.write_text(json.dumps(source))
    original = project.read_bytes()
    home = folder / "FreeShow-GPUI"
    home.mkdir()
    (home / "view.json").write_text('{"full_colors":true}')

    def saved():
        f = home / "session.json"
        if f.exists():
            for show in json.loads(f.read_text())["shows"]:
                if show["key"] == "meeting":
                    return show["data"]["layouts"]["main"]["slides"][1]

    with (OUT / "slide-flags.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            before = wait_for(saved)
            assert before == slide
            time.sleep(.9)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            send("Home")
            send("Control_L+o")
            live = wait_for(lambda: window("FreeShow • Output"))

            def pixels(name):
                pic = grab(live, name)
                if pic.getpixel((15, 15)) == (23, 51, 89):
                    return pic.tobytes()

            first = wait_for(lambda: pixels("flags-original"))
            send("Control_L+o")
            wait_for(lambda: not window("FreeShow • Output"))
            time.sleep(.7)
            frame = grab(desk, "slide-flags")
            side = round(min(310, max(200, frame.width*.193)))
            width = (frame.width - 2*side - 8)//4
            left = side + 4 + width
            caption = 84 + 5 + round((width - 10)*9/16) + 11
            assert frame.getpixel((left+width//4,caption)) == (205,139,255)
            click(desk, (left+18,102))
            wait_for(lambda: saved() == {k: v for k, v in slide.items() if k != "nextTimer"})
            grab(desk, "flags-removed")
            send("Control_L+o")
            live = wait_for(lambda: window("FreeShow • Output"))
            assert wait_for(lambda: pixels("flags-held")) == first
            send("Control_L+z")
            wait_for(lambda: saved() == before)
            assert wait_for(lambda: pixels("flags-undo")) == first
            assert original == project.read_bytes()
            print("Slide timer marker, full group color, exact undo and held output verified", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
