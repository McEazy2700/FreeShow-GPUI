"""Exercise four native forecast cards and an offline fallback on isolated X11.

Run like scripts/indicators.py with OUTPUT_DIRECTORY and EXECUTABLE arguments.
All values are synthetic. The fixture has no location or network endpoint.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from startup import close_window
from visual import OUT, grab, send, wait_for, window


START = 978307200  # 2001-01-01 00:00 UTC
BOX = (112, 140, 1696, 800)
SLIDES = [
    ("hourly", "#141c2b", False, False),
    ("fahrenheit", "#151d2b", True, False),
    ("daily", "#161e2b", True, True),
    ("unavailable", "#17202b", False, False),
]


def fixture(path):
    slides = {}
    x, y, w, h = BOX
    style = f"left:{x}px;top:{y}px;width:{w}px;height:{h}px;font-size:96px;color:#ffffff;"
    samples = {
        0: (10, "clearsky_day"),
        4: (20, "rain"),
        7: (-5, "snow"),
        12: (7, "fog"),
        36: (0, "clearsky_night"),
        60: (15, "rainandthunder"),
        84: (-10, "snow"),
    }
    points = [[START + hour * 3600, temp, 2.5, code]
              for hour, (temp, code) in samples.items()]
    for name, color, fahrenheit, long_range in SLIDES:
        weather = dict(size=100, useFahrenheit=fahrenheit, longRange=long_range)
        if name != "unavailable":
            weather["gpuiForecast"] = dict(updated=START, points=points)
        slides[name] = dict(group=name, settings=dict(color=color),
                            items=[dict(type="weather", style=style, weather=weather)])
    order = [dict(id=k, transition=dict(type="none"), mediaTransition=dict(type="none"))
             for k in slides]
    show = dict(name="Forecast rehearsal", settings=dict(activeLayout="main"),
                slides=slides, layouts=dict(main=dict(name="Main", slides=order)))
    path.write_text(json.dumps(["forecast", show]), encoding="utf-8")


def crop(pic, x, y, w, h):
    return pic.crop((round(x*pic.width/1920), round(y*pic.height/1080),
                     round((x+w)*pic.width/1920), round((y+h)*pic.height/1080)))


def count(pic, color):
    return sum(n for n, c in pic.getcolors(2**20)
               if max(abs(a-b) for a, b in zip(color, c)) < 4)


def inspect(pic, name):
    if name == "unavailable":
        region = crop(pic, *BOX)
        return count(region, (23, 32, 43)) > region.width * region.height * .997
    # A native disc, rain, snow and fog occupy different, predictable cards.
    colors = [(255, 203, 69), (69, 184, 255), (227, 246, 255), (181, 203, 229)]
    if name == "daily":
        colors = [(255, 203, 69), (164, 196, 255), (69, 184, 255), (227, 246, 255)]
    for i, color in enumerate(colors):
        x = BOX[0] + i * 424
        if count(crop(pic, x, 320, 424, 330), color) < 8:
            return False
        if count(crop(pic, x, 640, 424, 150), (255, 255, 255)) < 80:
            return False
    credit = crop(pic, 350, 854, 1220, 86)
    return sum(n for n, c in credit.getcolors(2**20) if min(c) > 125) > 50


def run(binary, tmp):
    path = tmp / "Weather.show"
    fixture(path)
    with (OUT/"weather.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(tmp), TZ="UTC", FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary, path], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (tmp/"FreeShow-GPUI/session.json").exists())
            time.sleep(.8)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            first = None
            for index, (name, color, _, _) in enumerate(SLIDES):
                if index:
                    send("Right")

                def capture():
                    pic = grab(audience, "weather-" + name)
                    if pic.getpixel((16, 16)) != tuple(bytes.fromhex(color[1:])):
                        return None
                    return pic if inspect(pic, name) else None

                frame = wait_for(capture)
                if index == 0:
                    first = frame
                elif index == 1:
                    # Converting temperatures changes the text on all four cards.
                    for i in range(4):
                        area = (BOX[0] + i * 424, 640, 424, 130)
                        def letters(im):
                            return crop(im, *area).convert("L").point(
                                lambda v: 255 if v > 150 else 0).tobytes()
                        assert letters(first) != letters(frame)
                        assert count(crop(frame, *area), (255, 255, 255)) > 80
                print("Verified weather", name, flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        run(Path(sys.argv[2]).resolve(), Path(temp))
