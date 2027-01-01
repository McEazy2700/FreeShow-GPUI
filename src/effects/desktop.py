"""Native effects workflow on the private 1600x900 Xvfb regression desktop."""
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x


def fixture(folder):
    home = folder / "FreeShow-GPUI"
    home.mkdir()

    def key(code, ctrl=True):
        return [dict(key=code, primary=ctrl, alt=False, shift=False)]

    keys = dict(preset="FreeShow", bindings=dict(
        effects_drawer=key("j"), first=key("home", False), audience=key("o")))
    (home/"shortcuts.json").write_text(json.dumps(keys))
    effect = dict(name="Tango", background="#052667", style="", items=[
        dict(type="rectangle", color="#ff8811", width=880, height=490, x=.5, y=.5)])
    book = home/"custom-effects.json"
    book.write_text(json.dumps(dict(tango=effect)))
    slide = dict(group="Welcome", settings=dict(color="#000000"), items=[item("")])
    show = dict(name="Effects rehearsal", slides=dict(a=slide),
                settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Standard", slides=[dict(id="a")])))
    path = folder/"rehearsal.fsproject"
    path.write_text(json.dumps(dict(name="Shapes", shows=[dict(key="shape", data=show)])))
    return path, book


def label(desk, name, tag, body=False):
    """Use the actual drawer labels so different font metrics won't shift clicks."""
    def locate():
        shot = grab(desk, "effect-"+tag)
        top = shot.height - (130 if body else 172)
        end = shot.height if body else top+42
        box = shot.crop((0, top, shot.width, end))
        data = io.BytesIO()
        box.resize((box.width*2, box.height*2)).save(data, format="PNG")
        output = subprocess.run(
            ["tesseract", "stdin", "stdout", "--psm", "6" if body else "7", "tsv"],
            check=True, stderr=subprocess.DEVNULL, input=data.getvalue(), capture_output=False,
            stdout=subprocess.PIPE).stdout.decode()
        (OUT/("effect-"+tag+".tsv")).write_text(output)
        for line in output.splitlines()[1:]:
            fields = line.split("\t")
            if len(fields) != 12:
                continue
            if re.sub("[^a-z]", "", fields[-1].lower()) != name.lower():
                continue
            xx, yy, w, h = map(int, fields[6:10])
            info = subprocess.check_output(["xwininfo", "-id", desk], text=True)
            ox, oy = [int(re.search(r"Absolute upper-left " + a + r":\s+(-?\d+)", info)[1])
                      for a in ("X", "Y")]
            return (round((xx+w/2)/2)-min(ox, 0),
                    round((yy+h/2)/2)+top-min(oy, 0))
    return wait_for(locate)


def run(app, folder):
    source, book = fixture(folder)

    def library():
        return json.loads(book.read_text())

    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
    with (OUT/"effect-rehearsal.log").open("wb") as log:
        process = subprocess.Popen([app, source], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (book.parent/"session.json").exists())

            def focus():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.35)

            def audience(tag, center, edge):
                send("Control_L+o")
                live = wait_for(lambda: window("FreeShow • Output"))

                def picture():
                    shot = grab(live, "effect-"+tag)
                    if (shot.getpixel((shot.width//2, shot.height//2)) == center
                            and shot.getpixel((10, 10)) == edge):
                        return shot.tobytes()

                result = wait_for(picture)
                focus()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))
                focus()
                return result

            def press(name, tag, body=False):
                click(desk, label(desk, name, tag, body))

            blue = (5, 38, 103)
            gold = (255, 136, 17)
            black = (0, 0, 0)
            focus()
            send("Home")
            send("Control_L+j")
            press("Tango", "library", True)
            press("Take", "preview")
            first = audience("published", gold, blue)
            press("Copy", "copy")
            press("Layers", "designer")
            press("Hide", "hide", True)
            wait_for(lambda: label(desk, "Show", "hidden", True))
            assert len(library()) == 1
            press("Save", "save")
            wait_for(lambda: len(library()) == 2)
            custom = library()
            assert custom["tango"]["items"][0].get("hidden") is None
            key = next(k for k in custom if k != "tango")
            assert custom[key]["name"] == "Tango copy"
            assert custom[key]["items"][0]["hidden"]
            assert audience("unchanged", gold, blue) == first
            press("Take", "republish")
            audience("after", blue, blue)
            press("Stop", "stop")
            audience("cleared", black, black)
            close_window(desk)
            assert process.wait(timeout=15) == 0
            print("Effects • load, publish, copy, hide, save, live isolation, retake and clear passed")
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as private:
        run(Path(sys.argv[2]).resolve(), Path(private))
