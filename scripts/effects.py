"""Test a live generated background with a locked and unlocked audience window."""
from pathlib import Path
import json
import os
import runpy
from selection import click as click_label
import subprocess
import sys
import tempfile
import time
from visual import OUT, ROOT, grab, wait_for, window, send, item
from panes import drag
from startup import close_window

def inspect(binary,folder):
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"effects.log").open("wb") as log:
        clip=ROOT/"tests/fixtures/motion.mp4"
        doc=dict(name="Cueing",settings={"activeLayout":"plan"},slides={"one":{"group":"Intro","items":[item("On air")]}},
            layouts={"plan":{"name":"Main","slides":[{"id":"one","transition":{"type":"none"}}]}})
        project=folder/"cue.fsproject"
        project.write_text(json.dumps(dict(name="Service",shows=[dict(key="intro",data=doc)],media=[str(clip)],audio=[],date="",agenda="",cols=4)))
        p=subprocess.Popen([binary,project],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            operator=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(1.1)
            grab(operator,"effects-open")
            time.sleep(.8)
            drag(operator,(354,129),(354,129))
            send("Home")
            time.sleep(1)
            grab(operator,"effects-home")
            send("Control_L+o")
            time.sleep(1.4)
            grab(operator,"effects-ctl")
            screen=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(1.1)
            send("Control_L+Shift_L+e")
            time.sleep(1)
            start=grab(operator,"effects-start")
            clean=grab(screen,"effects-before")
            def click(x,y):
                drag(operator,(x,start.height-y),(x,start.height-y))
            click(34,106)
            time.sleep(.9)
            grab(operator,"effects-draft")
            assert grab(screen,"effects-private").tobytes()==clean.tobytes(),"Preview leaked to audience"
            # New and Import precede Take live. Locate its rendered label
            # with the same helper as the effect designer regression.
            label=runpy.run_path(str(ROOT/"src/effects/desktop.py"))["label"]
            click_label(operator,label(operator,"Take","ocean-take"))
            def seen():
                frame=grab(screen,"effects-ocean")
                return frame if frame.tobytes()!=clean.tobytes() else None
            ocean=wait_for(seen)
            time.sleep(.6)
            grab(operator,"effects-operator")
            assert grab(screen,"effects-moving").tobytes()!=ocean.tobytes(),"Animation is frozen"
            send("l")
            click(35,151)
            assert grab(screen,"effects-locked").tobytes()!=clean.tobytes(),"Cleared under output lock"
            send("l")
            click(35,151)
            wait_for(lambda:grab(screen,"effects-clear").tobytes()==clean.tobytes())
            print("Private preview, live animation and lock passed.",flush=True)
            close_window(operator)
            assert p.wait(timeout=15)==0
        finally:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        inspect(Path(sys.argv[2]).resolve(),Path(folder))
