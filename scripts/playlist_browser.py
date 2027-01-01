"""Check playlist sorting, paging and selection on a private Xvfb display.

Use 1920x1280 Xvfb, xfwm4 and FREESHOW_TEST_DISPLAY=$DISPLAY.
    /usr/bin/python3 scripts/playlist_browser.py OUTPUT_DIR target/debug/freeshow-gpui
"""
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from selection import click
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x

BUTTON = (53, 59, 74)
ACCENT = (185, 9, 114)
NAMES = ["Intermission", "Fireside", "Breakout", "Keynote", "Lunch", "Highlights",
         "Coffee break", "Alpha rehearsal", "Gathering", "Evening reception",
         "Workshops", "Demonstration"]


def ranges(start, end, minimum, test):
    begin = None
    for n in range(start, end + 1):
        if n < end and test(n):
            if begin is None:
                begin = n
        elif begin is not None:
            if n - begin >= minimum:
                yield (begin, n)
            begin = None


def ocr(pic, rect, mode=6):
    src = pic.crop(rect).convert("L")
    src = src.resize((src.width * 3, src.height * 3))
    buf = BytesIO()
    src.point(lambda pixel: 0 if pixel > 155 else 255).save(buf, format="PNG")
    result = subprocess.run(["tesseract", "stdin", "stdout", "--psm", str(mode)],
                            input=buf.getvalue(), capture_output=True, check=True)
    return result.stdout.decode().lower()


def run(binary, folder):
    profile = folder / "FreeShow-GPUI"
    profile.mkdir()
    # No playable material is needed to navigate a local playlist library.
    data = {f"key{i:02}": dict(name=name, songs=[
        str(folder / f"Sample {n}.wav") for n in range(1, i + 2)
    ]) for i, name in enumerate(NAMES)}
    lists = profile / "audioPlaylists.json"
    lists.write_text(json.dumps(data))
    before = lists.read_bytes()
    shortcut = dict(key="p", primary=True, alt=False, shift=False)
    (profile / "shortcuts.json").write_text(json.dumps(
        dict(preset="FreeShow", bindings=dict(playlists=[shortcut]))))
    with (OUT / "playlist-browser.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   LP_NUM_THREADS="2", FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            time.sleep(.75)
            x.XMoveResizeWindow(display, int(desk, 16), 55, 50, 1660, 1120)
            x.XFlush(display)
            time.sleep(.9)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Control_L+p")

            def editor():
                pic = grab(desk, "playlist-editor")
                if pic.size == (1660, 1120) and pic.getpixel((1262, 240)) == ACCENT:
                    return pic

            pic = wait_for(editor)
            buttons = list(ranges(1000, 1345, 40, lambda k: pic.getpixel((k, 97)) == BUTTON))
            assert len(buttons) == 3, buttons
            click(desk, (sum(buttons[0]) // 2, 105))

            def browser(name, count):
                pic = grab(desk, name)
                rows = list(ranges(218, 1050, 25, lambda y: pic.getpixel((328, y)) == BUTTON))
                if len(rows) == count + 2:
                    return pic, rows

            pic, rows = wait_for(lambda: browser("playlist-browser", 10))
            names = ocr(pic, (320, rows[1][0], 910, rows[-2][1]))
            expected = sorted(NAMES, key=str.lower)
            indices = [names.find(item.lower()) for item in expected[:10]]
            assert min(indices) >= 0 and indices == sorted(indices), names
            y = rows[-1][0]
            paging = list(ranges(315, 680, 40, lambda k: pic.getpixel((k, y + 5)) == BUTTON))
            assert len(paging) == 2, paging
            click(desk, (sum(paging[-1]) // 2, y + 14))
            pic, rows = wait_for(lambda: browser("playlist-next", 2))
            names = ocr(pic, (320, rows[1][0], 910, rows[-2][1]))
            assert "lunch" in names and "workshops" in names, names
            click(desk, (348, rows[-2][0] + 14))
            pic = wait_for(editor)
            assert "workshops" in ocr(pic, (354, 232, 900, 263), 7)
            assert ocr(pic, (397, 132, 732, 216)).count("idle") == 2
            assert before == lists.read_bytes()
            print("Verified 12 sorted playlists, paging, selected name and idle decks.", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(), Path(folder))
