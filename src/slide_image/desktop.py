"""Use the isolated X11 desktop and private SaveFile portal to exercise File > Export slide image."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "song_export"))
from desktop import picker
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, wait_for, window, x

def run(folder, binary):
    show = folder / "Artwork.show"
    title = item("TEST", size=96, box=(460, 380, 700, 300))
    title["style"] += ";background-color:#ff0000;transform:rotate(90deg);"
    # Only the outside quarters of this image are safe to export. One
    # item trims the left 75% and turns around its original corner. The
    # other keeps the full box and zooms into the leftmost quarter.
    source_image = folder / "palette.png"
    tile = Image.new("RGB", (256, 128), "#ff00ff")
    tile.paste("#00ff00", (192, 0, 256, 64))
    tile.paste("#ffff00", (192, 64, 256, 128))
    tile.paste("#00ffff", (0, 0, 64, 128))
    tile.save(source_image)
    original_image = source_image.read_bytes()
    clip = dict(type="media", src=str(source_image), fit="fill",
                cropping=dict(type="clip", left=75),
                style="left:420px;top:100px;width:640px;height:220px;"
                      "transform-origin:top left;transform:rotate(90deg);")
    zoom = dict(type="media", src=str(source_image), fit="fill",
                cropping=dict(type="ppt", right=75),
                style="left:1160px;top:340px;width:540px;height:400px;")
    slide = dict(group="Opening", notes="PRIVATE", items=[title, clip, zoom])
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
            assert png.crop((700,330,920,730)).convert("L").histogram()[255] > 200
            for point, color in [
                ((260, 500), (0, 0, 0)), ((370, 655), (0, 255, 0)),
                ((260, 655), (255, 255, 0)), ((1170, 500), (0, 255, 255)),
                ((1690, 500), (0, 255, 255))
            ]:
                assert png.getpixel(point) == color, (point, png.getpixel(point), color)
            r, g, b = png.split()
            magenta = ImageChops.darker(r, b).point(lambda value: 255 if value > 5 else 0)
            low = g.point(lambda value: 255 if value < 3 else 0)
            assert not ImageChops.darker(magenta, low).getbbox(), "Hidden pixels escaped the crop"
            assert show.read_bytes() == source and chosen == [output]
            assert source_image.read_bytes() == original_image
            (OUT / "still-export.png").write_bytes(output.read_bytes())
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print("PNG save, rotated design, crop masks, zoom and original files verified")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(temp), Path(sys.argv[2]).resolve())
