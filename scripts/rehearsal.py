"""Exercise four portable FreeShow documents on an isolated X11 desktop."""
from pathlib import Path
import os
import json
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageChops
from visual import OUT, ROOT, display, x, grab, send, wait_for, window
from startup import close_window


def read(label):
    return subprocess.check_output(
        ["tesseract", str(OUT / (label + ".png")), "stdout", "--psm", "6"],
        text=True, stderr=subprocess.DEVNULL).upper()


def run(binary, name, words, rgb):
    source = ROOT / "tests" / "rehearsal" / (name + ".show")
    pristine = source.read_bytes()
    with tempfile.TemporaryDirectory() as folder, (OUT / (name + ".log")).open("wb") as log:
        env = {**os.environ, "XDG_DATA_HOME": folder}
        app = subprocess.Popen([binary, source], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(lambda: (Path(folder) / "FreeShow-GPUI/session.json").exists())
            def focus():
                # Output windows may transiently acquire keyboard focus at startup.
                time.sleep(.6)
                x.XSetInputFocus(display, int(desk,16), 2, 0)
                x.XFlush(display)
                time.sleep(.4)
            focus()
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            focus()
            send("Control_L+Shift_L+o")
            stage = wait_for(lambda: window("FreeShow • Stage"))
            focus()
            for index, expected in enumerate(words):
                if index:
                    send("Right")
                case = f"{name}-{index+1}"
                def content():
                    frame = grab(audience, case)
                    if max(abs(a-b) for a,b in zip(frame.getpixel((16,16)),rgb)) > 2:
                        return False
                    # FreeShow's generated arrangement uses a default fade.
                    # OCR can already read the lettering during that fade.
                    if name == "outing":
                        if frame.getextrema()[0][1] != 255:
                            return False
                        # The brightest text can reach 255 while antialiased
                        # edges are still changing by one intensity level.
                        time.sleep(.24)
                        if grab(audience, case).tobytes() != frame.tobytes():
                            return False
                    text = read(case)
                    assert all(v not in text for v in ("PRIVATE","RAIN PLAN","OMITTED","UNSCHEDULED")), text
                    return text if all(w in text for w in expected) else None
                print(case, wait_for(content).strip().replace("\n"," / "), flush=True)
                def notes():
                    frame = grab(stage, case+"-stage")
                    # The notes move lower when there is no next cue.
                    # Isolate the gold text so OCR cannot read the preview.
                    red,_,blue = frame.split()
                    mask = ImageChops.subtract(red,blue).point(lambda v: 255 if v > 60 else 0)
                    if not (box := mask.getbbox()):
                        return False
                    x,y,r,b = box
                    crop = mask.crop((x-10,y-10,r+10,b+10))
                    crop.resize((crop.width*2,crop.height*2)).save(OUT/(case+"-notes.png"))
                    frame.crop((0,50,frame.width,y-4)).save(OUT/(case+"-cue.png"))
                    return "PRIVATE" in read(case+"-notes") and expected[0] in read(case+"-cue")
                wait_for(notes)
            for a,b in {"response":[(1,4)], "outing":[(3,5),(4,6)]}.get(name,[]):
                with Image.open(OUT/f"{name}-{a}.png") as left, Image.open(OUT/f"{name}-{b}.png") as right:
                    assert left.convert("RGB").tobytes() == right.convert("RGB").tobytes(), (
                        f"Linked cues {a} and {b} differed"
                    )
            send("period")
            wait_for(lambda: all(maximum == 0 for _,maximum in grab(audience, name+"-clear").getextrema()))
            close_window(desk)
            assert app.wait(timeout=15) == 0
            assert source.read_bytes() == pristine, "Source changed during presentation"
            profile = Path(folder)/"FreeShow-GPUI"
            saved = json.loads((profile/"selection.json").read_text())
            show = json.loads(pristine)[1]
            entries = show["layouts"][show["settings"]["activeLayout"]]["slides"]
            # A disabled row still occupies a position. A repeated parent
            # contributes its children once per occurrence.
            last = {"gather":3, "stories":2, "response":3, "outing":6}[name]
            assert saved["cue"] == last and saved["slide"] == entries[-1]["id"], saved
            # With no launch arguments the same profile should recover the
            # imported document, without automatically opening live outputs.
            app = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT)
            desk = wait_for(lambda: window("FreeShow GPUI"))
            focus()
            assert not window("FreeShow • Output") and not window("FreeShow • Stage")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            focus()
            assert all(hi == 0 for _,hi in grab(audience, name+"-cold").getextrema()), "Startup exposed a cue"
            send("Home")
            with Image.open(OUT/(name+"-1.png")) as first:
                reference = first.convert("RGB").tobytes()
            wait_for(lambda: grab(audience, name+"-reopen").tobytes() == reference)
            close_window(desk)
            assert app.wait(timeout=15) == 0
            print(name, "restored the opening frame exactly", flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    exe = Path(sys.argv[2]).resolve()
    run(exe, "gather", [("COME", "COFFEE"), ("WORKSHOPS", "GARDEN"), ("TABLES", "SEAT")], (9,47,50))
    run(exe, "stories", [("SUNRISE", "MILL"), ("BRIDGE", "SING"), ("BOOTS", "SUN")], (243,235,217))
    run(exe, "response", [("GATHER", "REUNIMOS"), ("VOICE", "CADA"), ("LISTEN", "JUNTOS"),
                          ("GATHER", "REUNIMOS")], (36,25,64))
    run(exe, "outing", [("RIVER","SUNRISE"), ("WATER","BRIDGE"), ("LUNCH","TREES"),
                        ("REFILL","BOTTLES"), ("LUNCH","TREES"), ("REFILL","BOTTLES"),
                        ("MEET","FERRY")], (0,0,0))
