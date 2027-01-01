"""Check a single slide grant on the private REST test desktop.

Only a narrow strip of the toolbar is read to locate controls. No connection
settings or clipboard contents are captured.
"""
import base64
import io
import re
import subprocess
import time
from PIL import Image
from selection import click
from visual import wait_for


def exercise(desk, query, send):
    opts = dict(showId="demo", layoutId="main", index=0)
    send("get_slide_thumbnail", 400, **opts)
    info = subprocess.check_output(["xwininfo", "-id", desk], text=True)
    height = int(re.search(r"Height:\s+(\d+)", info)[1])
    click(desk, (13, 5))
    time.sleep(.5)
    click(desk, (95, 611 + height - 760))

    def control(rgb):
        data = subprocess.check_output(["import", "-window", desk,
                                        "-crop", "630x155+250+70", "png:-"])
        frame = Image.open(io.BytesIO(data)).convert("RGB")
        coords = [(i, j) for i in range(0, frame.width, 3)
                  for j in range(0, frame.height, 3) if frame.getpixel((i, j)) == rgb]
        if len(coords) > 100:
            xs, ys = zip(*coords)
            return 250 + (min(xs)+max(xs))//2, 70 + (min(ys)+max(ys))//2

    click(desk, wait_for(lambda: control((35, 101, 69))))
    time.sleep(.5)
    jpeg = query("get_slide_thumbnail", **opts)
    assert jpeg.startswith("data:image/jpeg;base64,")
    image = Image.open(io.BytesIO(base64.b64decode(jpeg.split(",", 1)[1], validate=True)))
    assert image.size == (960, 540) and image.format == "JPEG"
    assert image.convert("L").getextrema()[1] > 220
    send("get_slide_thumbnail", 400, **dict(opts, index=1))
    send("get_slide_thumbnail", 400, **dict(opts, layoutId="short"))
    # Move the pointer off the new Stop sharing button before matching its color.
    from visual import display, x, xt
    xt.XTestFakeMotionEvent(display, 0, 700, 360, 0)
    x.XFlush(display)
    click(desk, wait_for(lambda: control((138, 35, 67))))
    time.sleep(.5)
    send("get_slide_thumbnail", 400, **opts)
    click(desk, (449, 52))
    time.sleep(.4)
    print("Reviewed slide JPEG, wrong occurrence, alternate layout and revocation passed", flush=True)
