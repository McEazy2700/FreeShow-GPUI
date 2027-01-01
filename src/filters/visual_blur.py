"""Check still, alpha and moving-video blur in a real isolated X11 audience window."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from visual import OUT, ROOT, display, grab, item, send, wait_for, window, x
from startup import close_window


def fixture(folder):
    path = folder / "Blur.show"
    pic = folder / "edges.png"
    alpha = folder / "transparent.png"
    frame = Image.new("RGB", (960, 540), (255, 0, 0))
    frame.paste((0, 0, 255), (480, 0, 960, 540))
    frame.save(pic)
    frame = Image.new("RGBA", (960, 540), (0, 255, 0, 255))
    frame.paste((255, 0, 255, 0), (480, 0, 960, 540))
    frame.save(alpha)
    media = {
        "soft": dict(path=str(pic), filters="blur(18px)"),
        "raw": dict(path=str(pic)),
        "alpha": dict(path=str(alpha), filter="blur(12px)"),
        "movie": dict(path=str(ROOT / "tests/fixtures/motion.mp4"), loop=True, muted=True),
    }
    order = []
    slides = {}
    for name, bg, effect in [
        ("Source blur", "soft", None), ("Slide blur", "raw", "blur(36px)"),
        ("Sharp", None, None), ("Alpha", "alpha", None),
        ("Film blur", "movie", "blur(3px)"), ("Sharp film", None, None)
    ]:
        slides[name] = dict(group=name, settings=dict(color="#000000"),
                            items=[item(name, "#ffffff", 94, (80, 440, 1760, 200))])
        opts = dict(id=name, transition=dict(type="none"), mediaTransition=dict(type="none"))
        if bg:
            opts["background"] = bg
        if effect:
            opts["filter"] = effect
        order.append(opts)
    data = dict(name="Native blur tests", media=media, settings=dict(activeLayout="layout"),
                slides=slides, layouts=dict(layout=dict(name="Main", slides=order)))
    path.write_text(json.dumps(["blur", data]), encoding="utf-8")
    return path


def edge(pic):
    y = pic.height // 4
    row = [pic.getpixel((i, y)) for i in range(pic.width)]
    if row[pic.width//10][0] < 250 or row[-pic.width//10][2] < 250:
        return None
    if not all(r+b >= 250 and g <= 4 for r, g, b in row[pic.width//16:-pic.width//16]):
        return None
    return sum(30 < r < 225 for r, _, _ in row)


def alpha(pic):
    row = [pic.getpixel((i, pic.height//4)) for i in range(pic.width)]
    return (row[60][1] >= 250 and row[-60][1] < 4
            and sum(25 < g < 230 for _, g, _ in row) >= pic.width*.02
            and all(r < 4 and b < 4 for r, _, b in row))


def movie(pic, blurred):
    # Compare the fixed magenta-cyan edge to the same moving bars after
    # switching settings without seeking or reopening the linked decoder.
    scan = [pic.getpixel((i, pic.height//2))
            for i in range(round(pic.width*.73), round(pic.width*.94))]
    if min(scan[0][0], scan[-1][1], scan[0][2], scan[-1][2]) < 210:
        return False
    width = sum(30 < r < 225 and 30 < g < 225 and b > 200 for r, g, b in scan)
    return width > .024*pic.width if blurred else width < .015*pic.width


def run(binary, tmp):
    show = fixture(tmp)
    env = dict(os.environ, XDG_DATA_HOME=str(tmp), XDG_CONFIG_HOME=str(tmp/"config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
    with (OUT / "process.log").open("wb") as log:
        app = subprocess.Popen([binary, show], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (tmp / "FreeShow-GPUI/session.json").exists())
            time.sleep(.75)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.5)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))

            def capture(label, check):
                pic = grab(audience, "blur-" + label)
                return pic if check(pic) else None

            source = wait_for(lambda: capture("source", lambda p: (edge(p) or 0) > p.width*.025))
            width = edge(source)
            send("Right")
            slide = wait_for(lambda: capture("slide", lambda p: (edge(p) or 0) > width*1.5))
            send("Right")
            sharp = wait_for(lambda: capture("sharp", lambda p: edge(p) in range(4)))
            print("Edge widths in pixels", width, edge(slide), edge(sharp), flush=True)
            send("Right")
            wait_for(lambda: capture("alpha", alpha))
            print("Verified alpha with no magenta bleed", flush=True)
            for name, blurred in [("movie", True), ("restored", False)]:
                send("Right")
                first = wait_for(lambda: capture(name, lambda p: movie(p, blurred)))
                wait_for(lambda: capture(name+"-next",
                                         lambda p: movie(p, blurred) and p.tobytes()!=first.tobytes()))
                print("Verified changing movie frames", name, flush=True)
            close_window(desk)
            if app.wait(timeout=15):
                raise RuntimeError("Unexpected exit")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
