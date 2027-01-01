"""Start with no preferences, finish native setup and reopen the profile."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from startup import close_window
from visual import OUT, grab, send, wait_for, window


def run(binary, data, repeat, guide=False):
    profile = data / "FreeShow-GPUI"
    env = dict(os.environ, XDG_DATA_HOME=str(data), FREESHOW_FRAME_PROBE="1", LANG="C.UTF-8", LC_ALL="C.UTF-8")
    with (OUT / "welcome.log").open("ab") as log:
        app = subprocess.Popen([binary], env=env, stdout=log, stderr=log)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))

            def read(name):
                shot = grab(desk, name)
                return subprocess.check_output(
                    ["tesseract", str(OUT / (name + ".png")), "stdout", "--psm", "11"],
                    text=True, stderr=subprocess.DEVNULL).upper()

            marker = profile / "clock.txt"
            if not repeat:
                def welcome():
                    text = read("welcome-dialog")
                    return "WELCOME" in text and "STARTED" in text
                wait_for(welcome)
                assert not marker.exists()
                send("Tab")
                send("Tab")
                send("space")
                time.sleep(.35)
                grab(desk, "welcome-clock")
                send("Escape")
                if guide:
                    send("g")
                    wait_for(lambda: "GUIDE" in read("guide-intro"))
                    send("Right")
                    wait_for(lambda: "PROJECTS" in read("guide-projects"))
                    # Verify each highlighted pane after presentation, since
                    # software rendering may lag behind a burst of keys.
                    for index in range(2, 15):
                        send("Right")
                        expected = {4:"DRAWER", 8:"CREATING", 11:"OUTPUT", 14:"EDITING"}
                        if index in expected:
                            wait_for(lambda: expected[index] in read("guide-" + str(index)))
                    send("End")
                    wait_for(lambda: "BASICS" in read("guide-end"))
                send("Return")
                wait_for(lambda: marker.exists())
            assert marker.read_text().strip() == "24"
            assert (profile / "language.txt").read_text().strip() == "en"

            def operator():
                shot = read("welcome-reopen" if repeat else "welcome-finished")
                return "STARTED" not in shot and "SUNDAY" in shot
            wait_for(operator)
            assert not window("FreeShow • Output") and not window("FreeShow • Stage")
            close_window(desk)
            assert app.wait(timeout=12) == 0
            return marker.read_bytes()
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    exe = Path(sys.argv[2]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        saved = run(exe, root, False)
        assert run(exe, root, True) == saved
        print("New profile, clock preference, keyboard setup and reopening verified")
    with tempfile.TemporaryDirectory() as folder:
        run(exe, Path(folder), False, guide=True)
        print("Native guide, keyboard navigation and clean exit verified")
