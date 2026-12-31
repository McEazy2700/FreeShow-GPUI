"""Real XTest slide selection. Run under desktop-test.sh on isolated Xvfb."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x, xt


def fixture(project):
    slides = {}
    for name, text, bg, accent in [
        ("Doors", "Welcome", "#173359", "#79bdff"),
        ("Gathering", "Take a seat", "#3c255b", "#cd8bff"),
        ("Opening", "Our community", "#124847", "#51e8c6"),
        ("Reading", "A new day", "#582737", "#ff8aaf"),
        ("Reflection", "A quiet moment", "#392f51", "#ae9cf4"),
        ("Notices", "This week", "#423829", "#f6cf7f"),
        ("Closing", "See you soon", "#263d51", "#9cceff"),
    ]:
        slides[name] = dict(group=name, color=accent, settings=dict(color=bg),
                            items=[item(text, size=156)], notes="For the stage only")
    order = [dict(id=k, transition=dict(type="none")) for k in slides]
    # The second occurrence of Reading must still reference the original.
    order.insert(5, dict(id="Reading", transition=dict(type="none")))
    show = dict(name="Morning meeting", slides=slides, settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Service", slides=order)))
    project.write_text(json.dumps(dict(name="Sunday service", cols=4,
                                       shows=[dict(key="meeting", data=show)])))


def click(desk, point, keys=()):
    info = subprocess.check_output(["xwininfo", "-id", desk], text=True)
    dx, dy = [int(re.search(r"Absolute upper-left " + axis + r":\s+(-?\d+)", info)[1])
              for axis in ("X", "Y")]
    codes = [x.XKeysymToKeycode(display, x.XStringToKeysym(k.encode())) for k in keys]
    xt.XTestFakeMotionEvent(display, 0, dx + point[0], dy + point[1], 0)
    x.XFlush(display)
    time.sleep(.2)
    for code in codes:
        xt.XTestFakeKeyEvent(display, code, 1, 0)
    xt.XTestFakeButtonEvent(display, 1, 1, 0)
    # Intentionally release the keys before the mouse. This must never
    # degrade into a normal click and take the selected slide live.
    for code in reversed(codes):
        xt.XTestFakeKeyEvent(display, code, 0, 0)
    xt.XTestFakeButtonEvent(display, 1, 0, 0)
    x.XFlush(display)
    time.sleep(.45)


def run(binary, folder):
    project = folder / "selection.fsproject"
    fixture(project)
    state = folder / "FreeShow-GPUI/session.json"

    def saved():
        if state.exists():
            for show in json.loads(state.read_text())["shows"]:
                if show["key"] == "meeting":
                    return show["data"]

    def ids():
        return [s["id"] for s in saved()["layouts"]["main"]["slides"]]

    with (OUT / "selection.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def lookup(name, opened=True):
                try:
                    found = window(name)
                    return found if opened else not found
                except subprocess.CalledProcessError:
                    # xfwm4 may destroy a decoration during xwininfo's traversal.
                    return False

            desk = wait_for(lambda: lookup("FreeShow GPUI - Frame ready"))
            original = wait_for(saved)
            order = ids()
            time.sleep(1.2)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: lookup("FreeShow • Output"))

            def sample(name):
                pic = grab(audience, name)
                return pic if pic.getpixel((15, 15)) == (23, 51, 89) else None

            first = wait_for(lambda: sample("selection-live")).tobytes()
            send("Control_L+o")

            time.sleep(.6)
            wait_for(lambda: lookup("FreeShow • Output", opened=False))
            initial = grab(desk, "selection-empty")
            side = round(min(310, max(200, initial.width*.193)))
            column = (initial.width - 2*side - 8)//4

            def point(i):
                return side + 4 + column*i + column//2, 135

            def marked(name, columns):
                pic = grab(desk, name)
                # Count the cyan top edges only; a title or a caption
                # of a similar color below the thumbnail cannot satisfy it.
                for i in range(4):
                    left = side + 4 + column*i
                    area = pic.crop((left + 6, 78, left + column - 6, 99))
                    has_edge = area.getcolors(20000)
                    cyan = sum(count for count, color in has_edge if color == (103, 220, 255))
                    if (cyan > column*.7) != (i in columns):
                        return False
                return True

            click(desk, point(1), ["Control_L"])
            wait_for(lambda: marked("selection-first", [1]))
            click(desk, point(3), ["Control_L", "Shift_L"])
            wait_for(lambda: marked("selection", [1, 2, 3]))
            send("Control_L+o")
            audience = wait_for(lambda: lookup("FreeShow • Output"))

            def unchanged(name):
                # Autosave may finish before the corresponding GPUI repaint.
                time.sleep(.45)
                pic = wait_for(lambda: sample(name))
                assert pic.tobytes() == first, f"Live pixels changed in {name}"

            unchanged("selection-held")
            send("Control_L+d")
            wait_for(lambda: len(ids()) == 11)
            data, after = saved(), ids()
            assert after[:4] + after[7:] == order
            assert len(set(after[4:7]) - set(order)) == 3
            for old, new in zip(order[1:4], after[4:7]):
                assert data["slides"][old] == data["slides"][new]
            unchanged("selection-duplicate")
            send("Control_L+z")
            wait_for(lambda: saved() == original)
            unchanged("selection-undo")
            print("Verified Ctrl-click, Ctrl+Shift range, duplicate, exact undo and held output", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
