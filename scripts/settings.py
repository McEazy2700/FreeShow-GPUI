"""Exercise local settings in an empty profile on an isolated X11 desktop."""
import os
import subprocess
import sys
import tempfile
import time
from panes import drag
from startup import close_window
from visual import OUT, grab, send, wait_for, window


def exercise(profile, binary):
    from startup import existing_operator
    existing_operator(profile)
    env = {**os.environ, "XDG_DATA_HOME": profile, "FREESHOW_FRAME_PROBE": "1"}
    app = subprocess.Popen([binary], env=env)
    try:
        win = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
        time.sleep(.8)
        send("5")

        def stable(name, test):
            def capture():
                frame = grab(win, "settings-" + name)
                return frame if test(frame) else None
            return wait_for(capture)

        def pixels(frame, box, rgb):
            return sum(n for n, color in frame.crop(box).getcolors(2**20) if color == rgb)

        def settings(frame):
            x = frame.width // 2
            return pixels(frame, (x-100, 88, x+110, 282), (240, 0, 140)) > 240

        def click(x, y):
            drag(win, (x, y), (x, y))

        x = stable("list", settings).width // 2
        click(x, 179)
        stable("monitor", lambda im: pixels(im, (x-200, 298, x+200, 432), (36,40,50)) > 12000)
        time.sleep(4.2)
        grab(win, "settings-graphs")
        click(x-130, 266)
        stable("paused", lambda im: pixels(im, (240,85,x+100,125), (249,188,103)) > 6)
        send("5")
        stable("list-again", settings)
        click(x, 255)

        # Seven full-width inputs. A previous layout reduced each to 26 px.
        def form(im):
            return all(pixels(im, (x-55, y-12, x+115, y+12), (10,10,10)) > 1850
                       for y in range(228, 500, 44))
        stable("backup", form)
        print("Verified live graphs, pause and full-width local backup fields", flush=True)
        close_window(win)
        assert app.wait(timeout=10) == 0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        exercise(directory, sys.argv[2])
