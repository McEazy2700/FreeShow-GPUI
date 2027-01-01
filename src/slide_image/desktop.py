"""Use the isolated X11 desktop and private SaveFile portal to exercise File > Export slide image."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "song_export"))
from desktop import picker
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, wait_for, window, x

def run(folder, binary):
    show = folder / "Artwork.show"
    title = item("TEST", size=96, box=(460, 380, 700, 300))
    title["style"] += ";background-color:#ff0000;transform:rotate(90deg);"
    slide = dict(group="Opening", notes="PRIVATE", items=[title])
    layout = dict(name="Main", slides=[dict(id="one")])
    data = dict(name="Artwork", slides=dict(one=slide), settings=dict(activeLayout="main"),
                layouts=dict(main=layout))
    show.write_text(json.dumps(["key",data]))
    source = show.read_bytes()
    output = folder / "slide-1.png"
    with picker([output]) as (address, chosen), (OUT / "still.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   DBUS_SESSION_BUS_ADDRESS=address, FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary, show], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(1.5)
            click(desk, (13, 5))
            time.sleep(.5)
            menu = grab(desk, "still-menu")
            click(desk, (95, 611 + menu.height - 760))

            def save_button():
                frame = grab(desk, "still-preview")
                points = [(i,j) for i in range(300,750,3) for j in range(80,155,3)
                          if frame.getpixel((i,j))[:3] == (168,0,97)]
                if len(points) > 110:
                    xs,ys = zip(*points)
                    return ((min(xs)+max(xs))//2,(min(ys)+max(ys))//2)
            click(desk, wait_for(save_button))
            wait_for(output.is_file)
            png = Image.open(output).convert("RGB")
            assert png.size == (1920,1080) and png.getpixel((800,220)) == (255,0,0)
            assert png.getpixel((500,530)) != (255,0,0)
            assert sum(p == (255,255,255) for p in png.crop((700,330,920,730)).getdata()) > 200
            assert show.read_bytes() == source and chosen == [output]
            (OUT / "still-export.png").write_bytes(output.read_bytes())
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print("PNG save, rotated design bounds, white lettering and original show verified")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp), Path(sys.argv[2]).resolve())
