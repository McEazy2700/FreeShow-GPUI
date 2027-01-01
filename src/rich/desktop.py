"""Compare case mapping, letter/word advances and line spacing on the audience display."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]/"scripts"))
from visual import OUT, grab, item, send, wait_for, window
from startup import close_window


def rehearsal(binary, folder):
    project = folder/"type.fsproject"
    cues = {}
    for key, style in (
            ("ordinary", ""), ("tracking", "letter-spacing:16px;"),
            ("words", "word-spacing:100px;"), ("leading", "line-height:1.9em;"),
            ("uppercase", "text-transform:uppercase;")):
        layer = item("a new day\na new day" if key == "uppercase" else "A NEW DAY\nA NEW DAY",
                     size=108)
        layer["style"] += ";" + style
        cues[key] = dict(group=key, items=[layer])
    plan = dict(name="Main", slides=[dict(id=k, transition=dict(type="none")) for k in cues])
    document = dict(name="Type", slides=cues, layouts=dict(plan=plan), settings=dict(activeLayout="plan"))
    original = json.dumps(dict(name="Test", shows=[dict(key="d", data=document)], cols=4))
    project.write_text(original)
    with (OUT/"typography.log").open("wb") as log:
        proc = subprocess.Popen([binary, project], env=dict(os.environ, XDG_DATA_HOME=str(folder),
                                  FREESHOW_FRAME_PROBE="1"), stdout=log, stderr=log)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder/"FreeShow-GPUI/session.json").exists())
            time.sleep(.8)
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            measures = {}
            last = None
            for key in cues:
                if last is not None:
                    send("Right")

                def read():
                    mask = grab(audience, "type-"+key).convert("L").point(lambda v: 255 if v > 155 else 0)
                    box = mask.getbbox()
                    if box and mask.tobytes() != last:
                        return mask, box

                mask, (x1, y1, x2, y2) = wait_for(read)
                last = mask.tobytes()
                measures[key] = (x2-x1, y2-y1)
                print(key, measures[key], flush=True)
                assert x1 > 5 and y1 > 5 and x2 < mask.width-5 and y2 < mask.height-5
                if key == "ordinary":
                    original_mask = last
            width, height = measures["ordinary"]
            scale = mask.width / 1920
            for key, advance in [("tracking", 8*16), ("words", 2*100)]:
                assert abs(measures[key][0]-width-advance*scale) <= 6, measures
                assert abs(measures[key][1]-height) <= 3, measures
            assert abs(measures["leading"][1]-height-.7*108*scale) <= 5, measures
            assert original_mask == last, "Uppercase produced different visible text"
            close_window(desk)
            assert proc.wait(timeout=12) == 0
            assert project.read_text() == original
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=12)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        rehearsal(Path(sys.argv[2]).resolve(), Path(temp))
