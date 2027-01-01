"""Local host and live audience rehearsal, on disposable Xvfb only.

Run like scripts/stage_chat.py with OUTPUT_DIRECTORY and EXECUTABLE.
There are no participants. LAN invitations and connections stay disabled.
"""
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from selection import click
from startup import close_window
from visual import OUT, display, grab, item, send, wait_for, window, x, xt


def fixture(path):
    quiz = dict(name="Planet quiz", inputs=[{
        "type": "multi_choice", "question": "Which planet has rings?",
        "inputType": "buttons", "options": [
            {"value": "Mars"}, {"value": "Saturn", "isAnswer": True}, {"value": "Venus"},
        ]
    }])
    blue, gold, mint = "#aacfff", "#ffce72", "#82f6da"

    def block(x, y, w, h, fill):
        return dict(type="text", style=(
            f"left:{x}px;top:{y}px;width:{w}px;height:{h}px;"
            f"background-color:{fill};border-radius:20px;"))

    items = [
        item("PLANET QUIZ", gold, 54, (90, 84, 1740, 90)),
        item("{interaction_question?Lobby}", "#ffffff", 114, (55, 196, 1810, 175)),
    ]
    for i in range(3):
        left = 124 + i*570
        items.extend([
            block(left, 441, 532, 164, "#243858"),
            item("{interaction_input_options#%d?}" % (i+1),
                 blue, 86, (left, 441, 532, 164)),
        ])
    items.extend([
        item("ANSWER", mint, 50, (110, 710, 1700, 80)),
        item("{interaction_answer?Waiting}", "#ffffff", 118, (110, 788, 1700, 160)),
    ])
    slide = dict(group="Question", color=mint, settings=dict(color="#111e35"), items=items)
    order = [dict(id="question", transition=dict(type="none"), mediaTransition=dict(type="none"))]
    show = dict(name="Community quiz", settings=dict(activeLayout="main"),
                slides=dict(question=slide), layouts=dict(main=dict(name="Main", slides=order)))
    data = dict(manifest=dict(project=dict(id="main"), interactions=dict(quiz=quiz)))
    path.write_text(json.dumps(dict(name="Science night", cols=4,
                                    shows=[dict(key="science", data=show)], interchange_data=data)),
                    encoding="utf-8")


def words(pic):
    """Read a single bright text line, ignoring case and menu punctuation."""
    data = BytesIO()
    pic.convert("L").point(lambda v: 0 if v >= 145 else 255).save(data, format="PNG")
    got = subprocess.run(["tesseract", "stdin", "stdout", "--psm", "7"],
                         input=data.getvalue(), capture_output=True, timeout=5, check=True)
    return "".join(c for c in got.stdout.decode().lower() if c.isalnum())


def buttons(pic, color):
    """Locate 30 px high operator buttons in the interactions panel."""
    pixels = pic.load()
    rows = []
    for y in range(75, 420):
        start = None
        for x0 in range(248, pic.width - 242):
            if pixels[x0, y] == color:
                if start is None:
                    start = x0
            elif start is not None:
                # Sample the two horizontal edges, at a safe inset from corners.
                if (x0 - start > 32 and pixels[start+5, y-1] != color
                        and pixels[start+5, y+28] == color):
                    rows.append((start, y, x0, y+30))
                start = None
    return rows


def audience_text(window_id, name, lobby=False, published=False):
    expected = ["lobby" if lobby else "whichplanethasrings",
                "" if lobby else "marssaturnvenus",
                "saturn" if published else "waiting"]
    last = None

    def capture():
        nonlocal last
        frame = grab(window_id, "poll-" + name)

        def strip(top, bottom):
            return frame.crop((0, round(frame.height*top/1080),
                               frame.width, round(frame.height*bottom/1080)))

        if frame.getpixel((20, 20)) != (17, 30, 53):
            return None
        options = strip(433, 610)
        got = [words(strip(178, 405)),
               words(options) if options.convert("L").getextrema()[1] > 140 else "",
               words(strip(790, 978))]
        last = got
        return frame if got == expected else None

    try:
        shot = wait_for(capture)
    except RuntimeError as error:
        raise AssertionError(f"{name} expected {expected}, obtained {last}") from error
    print("Verified", name, *last, flush=True)
    return shot


def exercise(folder, binary):
    path = folder / "poll.fsproject"
    fixture(path)
    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder/"config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
    with (OUT/"poll.log").open("wb") as log:
        proc = subprocess.Popen([binary, path], stdout=log, stderr=subprocess.STDOUT, env=env)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder/"FreeShow-GPUI/session.json").exists())
            time.sleep(.9)

            def front():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.35)

            front()
            send("Home")
            send("Control_L+o")
            audience = wait_for(lambda: window("FreeShow • Output"))
            time.sleep(.9)
            lobby = audience_text(audience, "0-lobby", lobby=True)
            front()
            click(desk, (92, 10))
            # The View menu grows when new controls are added. Locate the
            # rendered command by name and wait for the menu's first paint.
            def interactions():
                menu = grab(desk, "poll-menu")
                left, top = 90, 26
                area = menu.crop((left, top, 325, min(menu.height, 620)))
                data = BytesIO()
                area.convert("L").point(lambda v: 0 if v >= 145 else 255).resize(
                    (area.width*2, area.height*2)).save(data, format="PNG")
                labels = subprocess.run(["tesseract", "stdin", "stdout", "--psm", "6", "tsv"],
                                        input=data.getvalue(), capture_output=True, timeout=10,
                                        check=True)
                for row in labels.stdout.decode().splitlines()[1:]:
                    fields = row.split("\t")
                    if len(fields) == 12 and fields[-1].lower() == "interactions":
                        x0, y0, width, height = map(int, fields[6:10])
                        return left+(2*x0+width)//4, top+(2*y0+height)//4

            click(desk, wait_for(interactions))

            def button(state, label, selected=False):
                color = (146, 37, 97) if selected else (52, 57, 73)
                # Leave the old button within the operator window so the
                # next button at the same position loses its hover color.
                xt.XTestFakeMotionEvent(display, 0, 540, 140, 0)
                x.XFlush(display)
                found = {}

                def locate():
                    pic = grab(desk, "poll-panel-" + state)
                    for rect in buttons(pic, color):
                        if rect not in found:
                            found[rect] = words(pic.crop(rect).resize(
                                ((rect[2]-rect[0])*3, 90)))
                        if found[rect] == label:
                            return rect
                    return None

                try:
                    left, top, right, bottom = wait_for(locate)
                except RuntimeError as error:
                    raise AssertionError(f"Missing {label} in {state}, found {found}") from error
                return ((left+right)//2, (top+bottom)//2)

            def press(*args, **kwargs):
                click(desk, button(*args, **kwargs))

            press("1-host", "host")
            press("2-ready", "begin", selected=True)
            collecting = audience_text(audience, "1-open")
            press("3-open", "closeandreview")
            # Waiting for the review controls first prevents a stale open
            # frame from passing the privacy check on a busy compositor.
            publish = button("4-review", "publishresults")
            review = audience_text(audience, "2-review")
            assert review.tobytes() == collecting.tobytes()
            click(desk, publish)
            live = audience_text(audience, "3-published", published=True)
            upper = (0, 0, live.width, round(live.height * .73))
            assert live.crop(upper).tobytes() == review.crop(upper).tobytes()
            subprocess.run(["import", "-window", audience, "-quality", "94",
                            str(OUT/"poll.jpg")], check=True)
            press("5-published", "hideresults")
            hidden = audience_text(audience, "4-hidden")
            assert hidden.tobytes() == collecting.tobytes()
            press("6-hidden", "end")
            press("7-confirm", "endsession")
            ended = audience_text(audience, "5-ended", lobby=True)
            assert ended.tobytes() == lobby.tobytes()
            grab(desk, "poll-panel-8-ended")
            close_window(desk)
            assert proc.wait(timeout=15) == 0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        exercise(Path(root), Path(sys.argv[2]).resolve())
