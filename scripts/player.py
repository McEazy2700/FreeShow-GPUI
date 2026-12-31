"""Test silent cueing and audience isolation with the real operator and native decoder."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
from PIL import ImageChops, ImageStat
from visual import OUT, ROOT, grab, wait_for, window, send, item
from panes import drag
from startup import close_window

def inspect(binary,folder):
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"player.log").open("wb") as log:
        clip=ROOT/"tests/fixtures/motion.mp4"
        doc=dict(name="Cueing",settings={"activeLayout":"plan"},slides={"one":{"group":"Intro","items":[item("On air")]}},
            layouts={"plan":{"name":"Main","slides":[{"id":"one","transition":{"type":"none"}}]}})
        project=folder/"cue.fsproject"
        project.write_text(json.dumps(dict(name="Service",shows=[dict(key="intro",data=doc)],media=[str(clip)],audio=[],date="",agenda="",cols=4)))
        p=subprocess.Popen([binary,project],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            operator=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(1.1)
            send("Home")
            send("Control_L+o")
            screen=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(1.1)
            send("Control_L+9")
            time.sleep(1.3)
            start=grab(operator,"player-start")
            clean=grab(screen,"player-before")
            width,height=start.size
            def click(x,y):
                drag(operator,(x,height-y),(x,height-y))
            click(76,100)
            time.sleep(1.5)
            preview=grab(operator,"player-preview")
            assert grab(screen,"player-private").tobytes()==clean.tobytes()
            # The test card has saturated colour bars. Verify preview
            # content before trying Take, so a missed click fails loudly.
            def bright(image):
                return sum(max(rgb)-min(rgb)>160 for rgb in
                    (image.get_flattened_data() if hasattr(image,"get_flattened_data") else image.getdata()))
            box=(10,height-121,170,height-31)
            assert bright(preview.crop(box))>4000,"No decoded video in preview"
            click(249,151)
            time.sleep(.6)
            held=grab(operator,"player-paused").crop(box)
            time.sleep(.4)
            assert grab(operator,"player-hold").crop(box).tobytes()==held.tobytes(),"Preview did not pause"
            assert grab(screen,"player-paused-private").tobytes()==clean.tobytes()
            click(627,151)
            def live():
                pic=grab(screen,"player-taken")
                return pic if bright(pic.resize((160,90)))>4000 else None
            taken=wait_for(live)
            # Exclude edges introduced by fitting the 16:9 preview.
            diff=ImageChops.difference(taken.resize((160,90)),held)
            error=sum(ImageStat.Stat(diff).mean)/3
            assert error<23,("Audience and paused preview disagree",error)
            time.sleep(.5)
            assert taken.tobytes()==grab(screen,"player-held").tobytes(),"Paused take resumed unexpectedly"
            print(f"Private preview, paused take, frame difference {error:.1f}",flush=True)
            close_window(operator)
            assert p.wait(timeout=15)==0
        finally:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        inspect(Path(sys.argv[2]).resolve(),Path(folder))
