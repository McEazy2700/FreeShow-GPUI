"""Check directed presenter messages on native stage and audience windows."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x


def exercise(root, app):
    profile = root / "FreeShow-GPUI"
    profile.mkdir()
    project = root / "service.fsproject"
    fixture(project)
    item = dict(kind="Chat", rect=[100,160,1720,760], size=118, bold=True,
                fg=0xffdc88, align="center", visible=True, label="")
    layout = dict(name="Presenter", items=[item], background=0x161624)
    stages = profile / "stages.json"
    stages.write_text(json.dumps(dict(active=0, layouts=[layout])))
    env = dict(os.environ, XDG_DATA_HOME=str(root), FREESHOW_FRAME_PROBE="1")
    proc = subprocess.Popen([app, project], env=env)
    try:
        desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
        time.sleep(.8)
        def front():
            x.XRaiseWindow(display, int(desk, 16))
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
        front()
        send("Home")
        send("3")
        time.sleep(1)
        shot = grab(desk, "stage-chat-panel")
        click(desk, (400,139))
        for key in "stand by":
            send("space" if key==" " else key)
        time.sleep(.6)
        grab(desk, "stage-chat-draft")
        click(desk, (865,140))
        time.sleep(.7)
        grab(desk, "stage-chat-send")
        send("Control_L+o")
        audience = wait_for(lambda: window("FreeShow • Output"))
        front()
        send("Control_L+Shift_L+o")
        stage = wait_for(lambda: window("FreeShow • Stage"))
        time.sleep(1)
        def count(im):
            return sum(n for n,rgb in im.getcolors(2**20) if rgb==(255,220,136))
        wait_for(lambda: count(grab(stage,"stage-chat-live"))>500)
        words = subprocess.check_output(["tesseract", str(OUT/"stage-chat-live.png"),
                                         "stdout","--psm","6"], text=True)
        assert "stand by" in words.lower(),words
        live = grab(audience,"stage-chat-audience")
        assert count(live)==0
        front()
        click(desk,(957,140))
        wait_for(lambda: count(grab(stage,"stage-chat-cleared"))==0)
        assert grab(audience,"stage-chat-still").tobytes()==live.tobytes()
        close_window(desk)
        assert proc.wait(timeout=10)==0
        for path in profile.rglob("*.json"):
            assert "stand by" not in path.read_text().lower(),path.name
        print("Verified directed stage message, clear, unchanged audience and storage",flush=True)
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as directory:
        exercise(Path(directory),sys.argv[2])
