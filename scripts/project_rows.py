"""Inspect actual project order, row locks and held output in a private Xvfb display."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from panes import drag
from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x


def exercise(binary, folder):
    path = folder / "rows.fsproject"
    fixture(path)
    service = json.loads(path.read_text())
    data = service["shows"][0]["data"]
    order = ["Doors", "Gathering", "Opening", "Reading", "Notices", "Closing"]
    service["shows"] = [
        {"key": key, "data": {**data, "name": key,
         "layouts": {"main": {"slides": [{"id": key}]}}}}
        for key in order
    ]
    service["interchange_data"] = {"entries": {"Closing": {"entry": {"type": "show", "locked": True}}}}
    path.write_text(json.dumps(service))
    raw = path.read_bytes()
    session = folder / "FreeShow-GPUI/session.json"
    def keys():
        return [s["key"] for s in json.loads(session.read_text())["shows"]]
    def point(n):
        return (94, 125 + 30*n)
    env = {**os.environ, "XDG_DATA_HOME": str(folder), "FREESHOW_FRAME_PROBE": "1"}
    with (OUT/"project-rows.log").open("wb") as log:
        app = subprocess.Popen([binary, path], env=env, stdout=log, stderr=log)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(session.exists)
            assert keys() == order
            time.sleep(1)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            send("Home")
            def output(name):
                send("Control_L+o")
                audience = wait_for(lambda: window("FreeShow • Output"))
                def ready():
                    p = grab(audience, name)
                    return p if p.getpixel((15, 15)) == (23, 51, 89) else None
                data = wait_for(ready).tobytes()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))
                time.sleep(.6)
                return data
            frame = output("rows-before")
            click(desk, point(1), ("Control_L",))
            click(desk, point(2), ("Shift_L",))
            grab(desk, "rows-selected")
            send("Down")
            moved = ["Doors","Reading","Gathering","Opening","Notices","Closing"]
            wait_for(lambda: keys() == moved)
            send("Delete")
            time.sleep(.5)
            assert keys() == moved
            grab(desk, "rows-confirmation")
            click(desk, (128, 704))
            wait_for(lambda: keys() == ["Doors","Reading","Notices","Closing"])
            send("Control_L+z")
            wait_for(lambda: keys() == moved)
            send("Control_L+z")
            wait_for(lambda: keys() == order)
            drag(desk, point(1), point(5))
            time.sleep(.5)
            grab(desk, "rows-locked")
            assert keys() == order
            drag(desk, point(1), point(3))
            wait_for(lambda: keys() == ["Doors","Opening","Reading","Gathering","Notices","Closing"])
            click(desk, point(1), ("Control_L",))
            send("Control_L+d")
            wait_for(lambda: len(keys()) == 7)
            assert len(set(keys())) == 7
            send("Control_L+z")
            wait_for(lambda: len(keys()) == 6)
            assert output("rows-after") == frame
            close_window(desk)
            assert app.wait(timeout=15) == 0
            assert path.read_bytes() == raw
            print("Row range, movement, delete confirmation, Undo, lock and output stability verified")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        exercise(Path(sys.argv[2]).resolve(), Path(folder))
