"""Apply formatting through the native text input, then check the live output."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
from visual import OUT, ROOT, grab, wait_for, window, send, item
from panes import drag
from startup import close_window

def inspect(binary,folder):
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"words.log").open("wb") as log:
        clip=ROOT/"tests/fixtures/motion.mp4"
        doc=dict(name="Cueing",settings={"activeLayout":"plan"},slides={"one":{"group":"Intro","items":[item("White RED")]}},
            layouts={"plan":{"name":"Main","slides":[{"id":"one","transition":{"type":"none"}}]}})
        project=folder/"cue.fsproject"
        project.write_text(json.dumps(dict(name="Service",shows=[dict(key="intro",data=doc)],media=[str(clip)],audio=[],date="",agenda="",cols=4)))
        p=subprocess.Popen([binary,project],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            operator=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(1.1)
            def click(x,y):
                drag(operator,(x,y),(x,y))
            click(354,126)
            send("2")
            time.sleep(1)
            edit=grab(operator,"words-editor")
            # Select three letters using GPUI's real multiline input.
            click(370,470)
            send("End")
            for _ in range(3):
                send("Shift_L+Left")
            send("Control_L+u")
            click(edit.width-170,478)
            time.sleep(1)
            grab(operator,"words-preview")
            click(939,700)
            time.sleep(.7)
            click(486,57)
            time.sleep(.7)
            send("Home")
            send("Control_L+o")
            screen=wait_for(lambda:window("FreeShow • Output"))
            def mixed():
                frame=grab(screen,"words-output")
                width,height=frame.size
                def count(box):
                    region=frame.crop(box)
                    values=list(region.get_flattened_data() if hasattr(region,"get_flattened_data") else region.getdata())
                    return sum(min(c)>218 for c in values),sum(r>196 and g<110 and b<165 for r,g,b in values)
                white,left=count((0,0,width//2,height))
                _,red=count((width//2,0,width,height))
                if white>85 and red>85 and left==0:
                    return frame
                return None
            wait_for(mixed)
            print("Keyboard selection and mixed formatting rendered correctly",flush=True)
            close_window(operator)
            assert p.wait(timeout=15)==0
        finally:
            if p.poll() is None:
                p.terminate()
                p.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        inspect(Path(sys.argv[2]).resolve(),Path(folder))
