"""Only run in a private 1600x900 Xvfb session like scripts/desktop-test.sh.

    /usr/bin/python3 src/captions/desktop.py OUTPUT_DIR target/debug/freeshow-gpui
"""
import io
import json
from PIL import ImageOps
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


def fixture(path):
    caption = {
        "type": "captions",
        "captions": {
            "roomId": "ignored",
            "showtime": 30,
            "style": "font-size:90px;font-weight:bold;color:#ffdd22;background-color:#224466;",
        },
        "style": "left:80px;top:760px;width:1760px;height:260px;",
    }
    title = item("Community announcements", "#ffffff", 90, (80, 220, 1760, 300))
    slides = dict(a=dict(group="Test", items=[title, caption], settings=dict(color="#142444")))
    show = dict(name="Caption test", slides=slides, settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Main", slides=[dict(id="a", transition=dict(type="none"))])))
    path.write_text(json.dumps(["captions", show]), encoding="utf-8")


def count(pic):
    lower = pic.crop((0, int(pic.height * .7), pic.width, pic.height))
    data = lower.get_flattened_data() if hasattr(lower, "get_flattened_data") else lower.getdata()
    return sum(r > 220 and g > 180 and b < 90 for r, g, b in data)


def caption_button(pic):
    # Use the rendered label. Adding a destination to Live must not redirect
    # the click to Icecast or another streaming panel.
    top = pic.height - 180
    band = ImageOps.invert(pic.crop((0, top, 465, top + 42)).convert("L"))
    buf = io.BytesIO()
    band.resize((band.width * 3, band.height * 3)).save(buf, "PNG")
    words = subprocess.run(["tesseract", "stdin", "stdout", "--psm", "7", "tsv"],
                           input=buf.getvalue(), capture_output=True, check=True).stdout
    for line in words.decode().splitlines()[1:]:
        parts = line.split("\t")
        if len(parts) == 12 and parts[11].lower() == "captions":
            left, y, width, height = map(int, parts[6:10])
            return (left + width // 2) // 3, top + (y + height // 2) // 3


def open_captions(desk):
    send("Control_L+0")
    point = wait_for(lambda: caption_button(grab(desk, "captions-live-tray")))
    click(desk, point)
    # Check that the tray closed before typing into the draft.
    wait_for(lambda: not caption_button(grab(desk, "captions-panel")))


def run(binary, folder):
    project = folder / "Caption.show"
    fixture(project)
    with (OUT / "captions.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"))
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())

            def ready():
                pic = grab(desk, "captions-ready")
                logo = pic.crop((0, 20, 240, 75)).getcolors(20000)
                return pic if sum(n for n, (r, g, b) in logo
                                  if r > 175 and g < 85 and b > 75) > 90 else None

            initial = wait_for(ready)
            assert initial.size in {(1248, 748), (1260, 760)}, "Use 1600x900 Xvfb with default font scaling"
            time.sleep(.5)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            open_captions(desk)
            click(desk, (395, 306))
            for key in "live caption":
                send("space" if key == " " else key)
            click(desk, (430, 420))  # Hold and return focus to the desk
            def preview(name):
                shot = grab(desk, name)
                # The center panel has its own private preview below the input.
                colors = shot.crop((440, 342, 830, 380)).getcolors(20000)
                return sum(n for n, (r, g, b) in colors if min(r, g, b) > 205)

            wait_for(lambda: preview("captions-draft") > 100)

            def output(name):
                # The audience window can cover operator controls on one screen.
                # Open it to sample the scene, then close it for the next action.
                send("Control_L+o")
                audience = wait_for(lambda: window("FreeShow • Output"))

                def painted():
                    pic = grab(audience, name)
                    return pic if pic.getpixel((10, 10)) == (20, 36, 68) else None

                pic = wait_for(painted)
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                send("Control_L+o")
                time.sleep(.5)
                wait_for(lambda: not window("FreeShow • Output"))
                return pic

            private = output("captions-private")
            assert count(private) == 0, "Private preview appeared on output"
            click(desk, (297, 420))  # Send caption
            live = output("captions-live")
            yellow = count(live)
            backdrop = sum(n for n, color in live.getcolors(65536) if color == (34, 68, 102))
            print("Caption glyph and backdrop pixels", yellow, backdrop, flush=True)
            assert yellow > 500 and backdrop > 1500
            text = subprocess.check_output(
                ["tesseract", str(OUT / "captions-live.png"), "stdout", "--psm", "6"], text=True)
            assert "live caption" in text.lower(), text
            click(desk, (561, 420))  # Erase private draft without affecting the audience
            wait_for(lambda: preview("captions-blank-draft") < 80)
            assert output("captions-erased").tobytes() == live.tobytes()
            click(desk, (855, 102))  # Stop captions
            assert output("captions-stopped").tobytes() == private.tobytes()
            print("Verified private draft, Send, Erase draft and Stop captions", flush=True)
            close_window(desk)
            if app.wait(timeout=15):
                raise RuntimeError("Operator exited abnormally")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
