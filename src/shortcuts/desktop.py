"""Exercise optional presenter keys and project boundaries on private X11."""
from pathlib import Path
import io
import json
import os
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"scripts"))
from visual import OUT, display, grab, item, send, wait_for, window, x, xt
from selection import click
from startup import close_window


def show(name, texts):
    slides, plan = {}, []
    for i, text in enumerate(texts, 1):
        key = f"slide{i}"
        slides[key] = dict(group="Verse", items=[item(text, size=125)])
        plan.append(dict(id=key, disabled=text=="Skip", transition=dict(type="none")))
    return dict(key=name, data=dict(name=name, slides=slides, settings=dict(activeLayout="main"),
                                    layouts=dict(main=dict(name="Default", slides=plan))))


def exercise(binary, folder):
    project = folder/"keyboard.fsproject"
    data = dict(name="Keyboard", cols=4, shows=[
        show("Opening", ["OPEN", "SECOND", "Skip", "4. Zebra"]+["Middle"]*7+["TWELVE"]),
        show("Break", ["Skip", "END"])])
    original = json.dumps(data)
    project.write_text(original)
    profile = folder/"FreeShow-GPUI"
    prefs = profile/"view.json"
    with (OUT/"keys.log").open("wb") as log:
        def launch():
            return subprocess.Popen([binary, project], env=dict(os.environ, XDG_DATA_HOME=str(folder),
                                    FREESHOW_FRAME_PROBE="1"), stdout=log, stderr=log)
        proc = launch()
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (profile/"session.json").exists())
            time.sleep(1)
            click(desk, (1185, 52))
            def find(token):
                img=grab(desk,"keyboard-settings")
                left,top=246,80
                region=img.crop((left,top,img.width-242,300))
                data=io.BytesIO()
                region.convert("L").point(lambda v: 0 if v>=145 else 255).resize(
                    (region.width*2,region.height*2)).save(data,format="PNG")
                tsv=subprocess.check_output(["tesseract","stdin","stdout","--psm","11","tsv"],
                    input=data.getvalue(),stderr=subprocess.DEVNULL).decode()
                for row in tsv.splitlines()[1:]:
                    r=row.split("\t")
                    if len(r)==12 and r[11].strip("()[]").lower()==token:
                        x0,y0,width,height=map(int,r[6:10])
                        return (left+(2*x0+width)//4,top+(2*y0+height)//4)
            click(desk, wait_for(lambda:find("keyboard")))
            for token, key in [("numbers","number_keys"), ("letter","auto_letter_shortcut"),
                               ("next","next_item")]:
                click(desk, wait_for(lambda:find(token)))
                wait_for(lambda: prefs.exists() and json.loads(prefs.read_text()).get(key))
            close_window(desk)
            assert proc.wait(timeout=12)==0
            proc = launch()
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            time.sleep(1)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            x.XSetInputFocus(display, int(desk,16), 2, 0)
            x.XFlush(display)

            def frame(label, word):
                def matches():
                    img = grab(audience,"keys-"+label)
                    text = subprocess.check_output(["tesseract", str(OUT/("keys-"+label+".png")),
                                                   "stdout", "--psm", "6"], text=True,
                                                   stderr=subprocess.DEVNULL)
                    return img.tobytes() if word in text.upper() else None
                pixels = wait_for(matches)
                print("Keyboard",label,word,flush=True)
                return pixels

            base = frame("start","OPEN")
            for key in "12":
                code = x.XKeysymToKeycode(display, x.XStringToKeysym(key.encode()))
                for down in (1,0):
                    xt.XTestFakeKeyEvent(display, code, down, 0)
            x.XFlush(display)
            end = frame("two-digits","TWELVE")
            send("Right")
            frame("next-show","END")
            send("Left")
            assert frame("previous-show","TWELVE")==end
            send("z")
            zebra = frame("initial","ZEBRA")
            send("3")
            time.sleep(.8)
            assert frame("disabled","ZEBRA")==zebra
            send("l")
            send("2")
            time.sleep(.8)
            assert frame("locked","ZEBRA")==zebra
            send("l")
            send("2")
            frame("unlocked","SECOND")
            send("Home")
            assert frame("return","OPEN")==base
            close_window(desk)
            assert proc.wait(timeout=12)==0
            assert project.read_text()==original
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[2]).resolve(), Path(tmp))
