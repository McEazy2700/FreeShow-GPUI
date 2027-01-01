"""Spoken Scripture rehearsal, only for an isolated 1600x900 Xvfb session.

    /usr/bin/python3 src/scripture/spoken/desktop.py OUTPUT_DIR target/debug/freeshow-gpui

Uses the same XTest and audience fixture as src/captions/desktop.py.
No audio, external service, clipboard access or real Bible text is used.
"""
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from PIL import ImageOps

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "src/captions"))
from visual import OUT, display, grab, send, wait_for, window, x
from desktop import fixture, open_captions
from selection import click
from startup import close_window


def words(image, box, mode=6):
    band = ImageOps.invert(image.crop(box).convert("L"))
    data = io.BytesIO()
    band.resize((band.width * 2, band.height * 2)).save(data, "PNG")
    result = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", str(mode), "tsv"],
        input=data.getvalue(), capture_output=True, check=True,
    )
    found = []
    for line in result.stdout.decode().splitlines()[1:]:
        fields = line.split("\t")
        if len(fields) == 12 and fields[11].strip():
            left, top, width, height = map(int, fields[6:10])
            found.append((fields[11].lower(), box[0] + (left + width // 2) // 2,
                          box[1] + (top + height // 2) // 2))
    return found


def present_button(pic):
    # Only an explicit selection enables the colored Add & present button.
    top = pic.height - 180
    region = pic.crop((0, top, pic.width, top + 42))
    areas = [(x0, y0) for y0 in range(0, region.height, 2)
             for x0 in range(350, region.width, 2)
             if region.getpixel((x0, y0)) == (86, 32, 62)]
    if len(areas) < 350:
        return None
    xs, ys = zip(*areas)
    return (min(xs) + max(xs)) // 2, top + (min(ys) + max(ys)) // 2


def run(binary, folder):
    source = folder / "Rehearsal.show"
    fixture(source)
    profile = folder / "FreeShow-GPUI"
    shelf = profile / "scripture"
    shelf.mkdir(parents=True)
    edition = [["Jean 3:16", "BEACON"], ["John 3:16", "BRIDGE"], ["John 3:17", "HARBOR"]]
    (shelf / "edition-Rehearsal.json").write_text(json.dumps(edition))
    state = profile / "session.json"
    with (OUT / "spoken-scripture.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"))
        app = subprocess.Popen([binary, source], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI"))
            wait_for(state.exists)

            def focus():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.4)

            def entered():
                pic = grab(desk, "spoken-ready")
                colors = pic.crop((0, 20, 240, 75)).getcolors(20000)
                return pic if pic.size in {(1248, 748), (1260, 760)} and sum(
                    n for n, (r, g, b) in colors if r > 175 and g < 85 and b > 75
                ) > 90 else None

            start = wait_for(entered)
            focus()
            send("Home")
            width, height = start.size
            body = (520, height - 125, width - 18, height - 2)
            controls = (0, height - 180, width - 10, height - 130)
            draft = "private jean chapitre trois verset seize"

            def output(name, expected=None):
                send("Control_L+o")
                audience = wait_for(lambda: window("FreeShow • Output"))

                def painted():
                    pic = grab(audience, name)
                    if expected is None:
                        return pic if pic.getpixel((10, 10)) == (20, 36, 68) else None
                    tokens = words(pic, (0, 0, pic.width, pic.height))
                    return pic if any(expected in t for t, _, _ in tokens) else None

                result = wait_for(painted)
                focus()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))
                time.sleep(.35)
                return result

            def enter(text):
                for key in text:
                    send("space" if key == " " else key)

            def lookup(name, target):
                pic = grab(desk, name)
                label = " ".join(t for t, _, _ in words(pic, body))
                if "suggested" in label and target in label:
                    assert not present_button(pic), "Suggestion was selected automatically"
                    return pic

            def reviewed(name, targets):
                pic = grab(desk, name)
                if not present_button(pic):
                    return None
                label = " ".join(t for t, _, _ in words(pic, body))
                return pic if all(t in label for t in targets) else None

            def passages():
                return [row["data"] for row in json.loads(state.read_text())["shows"]
                        if row["data"].get("origin") == "scripture"]

            original = output("spoken-baseline")
            open_captions(desk)
            click(desk, (396, 310))
            enter(draft)

            def find_caption():
                pic = grab(desk, "spoken-draft")
                for token, x0, y0 in words(pic, (607, 401, 840, 449), 7):
                    if "scripture" in token or "find" in token:
                        return x0, y0

            click(desk, wait_for(find_caption))
            wait_for(lambda: lookup("spoken-caption-suggestion", "beacon"))
            click(desk, (570, height - 88))
            wait_for(lambda: reviewed("spoken-caption-review", ["beacon"]))
            assert output("spoken-private-review").tobytes() == original.tobytes()
            assert not passages() and not (shelf / "readings.json").exists()

            click(desk, (210, height - 151))
            send("Control_L+a")
            enter("john three sixteen to seventeen")
            send("Return")
            wait_for(lambda: lookup("spoken-query-suggestion", "bridge"))
            click(desk, (570, height - 88))
            reviewed_frame = wait_for(lambda: reviewed("spoken-range-review", ["bridge", "harbor"]))
            assert output("spoken-private-range").tobytes() == original.tobytes()
            assert not passages()
            assert any("present" in token for token, _, _ in words(reviewed_frame, controls, 7))
            click(desk, present_button(reviewed_frame))
            show, = wait_for(passages)
            assert len(show["slides"]) == 2
            output("spoken-first", "bridge")
            send("Right")
            output("spoken-next", "harbor")
            close_window(desk)
            assert app.wait(timeout=15) == 0
            assert (shelf / "readings.json").is_file()
            for path in profile.rglob("*.json"):
                assert draft not in path.read_text().lower(), path.name
            print("Spoken Scripture OK: private caption and typed range, explicit take, next verse")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
