"""Check reviewed, positioned native video boxes on disposable Xvfb only."""
from pathlib import Path
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from PIL import ImageChops, ImageStat

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"scripts"))
from visual import OUT, ROOT, display, grab, send, wait_for, window, x
from selection import click
from startup import close_window


def project(folder):
    clip = str(ROOT/"tests/fixtures/motion.mp4")
    def video(left):
        return dict(type="media", mediaType="file", src=clip, fit="fill",
                    style=f"left:{left}px;top:312px;width:768px;height:432px;")
    cropped = video(1056)
    cropped["cropping"] = dict(type="clip", left=25, right=25)
    items = [video(96), cropped]
    slides = dict(one=dict(group="Videos", settings=dict(color="#172439"), items=items),
                  two=dict(group="Blank", settings=dict(color="#214634"), items=[]))
    entries = [dict(id=i, transition=dict(type="none"),
                    mediaTransition=dict(type="none")) for i in slides]
    doc = dict(name="Local item rehearsal", settings=dict(activeLayout="main"),
               slides=slides, layouts=dict(main=dict(name="Tests", slides=entries)))
    path = folder/"items.fsproject"
    path.write_text(json.dumps(dict(name="Local item test", shows=[dict(key="v", data=doc)], cols=4)))
    return path


def press(desk, color, case):
    def locate():
        pic = grab(desk, "items-"+case)
        for y in range(pic.height-170, pic.height-10):
            points = [i for i in range(0, 250) if pic.getpixel((i, y)) == color]
            if len(points)>88:
                return (points[0]+points[-1])//2, y+16
    point = wait_for(locate)
    time.sleep(.55)
    # ImageMagick crops the 12 px invisible GPUI border if xfwm has
    # placed it outside the virtual screen. XTest uses the full origin.
    info = subprocess.check_output(["xwininfo", "-id", desk], text=True)
    delta = [int(re.search(r"Absolute upper-left " + axis + r":\s+(-?\d+)", info)[1])
             for axis in ("X", "Y")]
    click(desk, tuple(n - min(0, d) for n,d in zip(point, delta)))


def run(binary,folder):
    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
    with (OUT/"items.log").open("wb") as log:
        app = subprocess.Popen([binary, project(folder)], env=env,
                               stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            wait_for(lambda:(folder/"FreeShow-GPUI/session.json").exists())
            time.sleep(.95)
            x.XSetInputFocus(display, int(desk,16), 2, 0)
            x.XFlush(display)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda:window("FreeShow • Output"))
            def blank(name,color=(23,36,57)):
                pic = grab(audience,"items-"+name)
                return pic if pic.getcolors(1)==[(pic.width*pic.height,color)] else None
            wait_for(lambda:blank("before"))
            x.XRaiseWindow(display, int(desk,16))
            x.XSetInputFocus(display, int(desk,16), 2, 0)
            x.XFlush(display)
            time.sleep(.45)
            send("Control_L+9")
            press(desk,(122,35,87),"controls")
            assert blank("private")
            press(desk,(156,37,66),"review")
            def capture(case):
                pic=grab(audience,"items-"+case)
                # Source: 16:9 in the first rectangle. Duplicate: a centered
                # 50% crop in the second. Everything around it must stay clear.
                def crop(l,t,r,b):
                    return pic.crop((round(l*pic.width/1920),round(t*pic.height/1080),
                                     round(r*pic.width/1920),round(b*pic.height/1080)))
                full=crop(96,312,864,744)
                if sum(n for n,c in full.getcolors(2**20) if max(c)-min(c)>145) < full.width*full.height*.24:
                    return None
                actual=crop(1260,324,1620,732)
                ref=crop(300,324,660,732)
                if sum(ImageStat.Stat(ImageChops.difference(actual,ref)).mean)>12:
                    return None
                for rect in [(1080,324,1220,725),(1660,324,1800,725),(50,30,1870,275)]:
                    if not crop(*rect).getcolors(1) or crop(*rect).getpixel((0,0)) != (23,36,57):
                        return None
                assert pic.getpixel((12,12))==(23,36,57)
                return pic
            first=wait_for(lambda:capture("live"))
            def changed():
                now=capture("motion")
                return now if now and now.tobytes()!=first.tobytes() else None
            wait_for(changed)
            send("l")
            time.sleep(.9)
            locked=wait_for(lambda:capture("locked"))
            time.sleep(.5)
            assert locked.tobytes()==grab(audience,"items-held").tobytes()
            send("l")
            time.sleep(.5)
            send("F1")
            wait_for(lambda:blank("hidden",(0,0,0)))
            send("F1")
            wait_for(lambda:capture("restored"))
            send("Right")
            wait_for(lambda:blank("next",(33,70,52)))
            send("Left")
            wait_for(lambda:capture("return"))
            send("period")
            wait_for(lambda:blank("clear",(0,0,0)))
            send("Home")
            wait_for(lambda:blank("revoked"))
            time.sleep(.7)
            assert blank("revoked-late")
            print("Verified review, shared crops, motion, lock, media mask, retake and revocation",flush=True)
            close_window(desk)
            assert app.wait(timeout=15)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as root:
        run(Path(sys.argv[2]).resolve(),Path(root))
