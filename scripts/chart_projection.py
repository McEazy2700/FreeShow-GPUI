"""Project the round-trip PowerPoint chart fixture in a private X11 session."""
from visual import OUT, grab, window, wait_for, send
from startup import close_window
from pathlib import Path
import os
import sys
import tempfile
import subprocess
import time

with tempfile.TemporaryDirectory() as tmp:
    app=subprocess.Popen([sys.argv[2],sys.argv[3]],env={**os.environ,"XDG_DATA_HOME":tmp,"FREESHOW_FRAME_PROBE":"1"})
    try:
        desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
        wait_for(lambda:(Path(tmp)/"FreeShow-GPUI/session.json").is_file())
        time.sleep(.7)
        send("Home")
        send("Control_L+o")
        output=wait_for(lambda:window("FreeShow • Output"))
        time.sleep(.7)
        previous=None
        areas=[]
        for i,name in enumerate(["bars","line","pie","ring"]):
            if i:
                send("Right")
            time.sleep(.75)
            def visible():
                shot=grab(output,"office-"+name)
                return shot if shot.tobytes()!=previous else None
            shot=wait_for(visible)
            previous=shot.tobytes()
            hist=shot.getcolors(2**22)
            saturated=sum(n for n,c in hist if max(c)-min(c)>75 and max(c)>115)
            print(name, saturated, shot.getpixel((400,212)),flush=True)
            assert saturated>500
            areas.append(saturated)
            if i in (2,3):
                assert (max(shot.getpixel((400,212)))<55)==(i==3)
            if i==0:
                counts=[sum(n for n,p in hist if max(abs(a-b) for a,b in zip(p,ref))<10)
                        for ref in [(214,69,135),(25,178,133),(28,117,225)]]
                assert counts[2]>counts[0]>counts[1]>50,counts
        assert areas[2]>areas[3]>areas[1]*10,areas
        close_window(desk)
        assert app.wait(timeout=15)==0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
