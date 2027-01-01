"""Select the short OnStage arrangement on the isolated rehearsal desktop."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image
from selection import click
from startup import close_window
from visual import ROOT, OUT, display, grab, send, wait_for, window, x


def exercise(binary, folder):
    source = ROOT / "tests/rehearsal/outing.show"
    raw = source.read_bytes()
    show = json.loads(raw)[1]
    base = show["settings"]["activeLayout"]
    short = next(k for k, layout in show["layouts"].items() if layout["name"] == "Short")

    def layout():
        path = Path(folder) / "FreeShow-GPUI/session.json"
        if path.exists():
            return next((s["data"]["settings"]["activeLayout"] for s in
                         json.loads(path.read_text())["shows"]
                         if s["data"]["name"] == "River walk"), None)

    with (OUT/"layout.log").open("wb") as log:
        app = subprocess.Popen([binary, source], env={**os.environ, "XDG_DATA_HOME": folder},
                               stdout=log, stderr=log)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(lambda: layout() == base)
            time.sleep(1.5)
            frame = grab(desk, "layout-default")
            click(desk, (345, frame.height - 58))
            wait_for(lambda: layout() == short)
            grab(desk, "layout-short")
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            wait_for(lambda: "IsViewable" in subprocess.check_output(
                ["xwininfo", "-id", audience], text=True))
            time.sleep(.6)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            # Compare directly with the full layout projected by rehearsal.py.
            for i in [1, 2, 7]:
                if i != 1:
                    send("Right")
                with Image.open(OUT/f"outing-{i}.png") as original:
                    reference = original.convert("RGB").tobytes()
                wait_for(lambda: grab(audience, f"short-{i}").tobytes() == reference)
            for shortcut, target in (("Control_L+z", base), ("Control_L+y", short)):
                send(shortcut)
                wait_for(lambda: layout() == target)
                assert grab(audience, "held-" + target).tobytes() == reference
            close_window(desk)
            assert app.wait(timeout=15) == 0
            assert raw == source.read_bytes()
            print("Short arrangement, undo, redo and held audience frame verified")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        exercise(Path(sys.argv[2]).resolve(), folder)
