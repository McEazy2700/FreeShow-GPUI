"""Measure to actual operator pixels, using an empty disposable profile on Xvfb."""
from visual import OUT, wait_for, window, grab, send
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time

def measure(binary,profile,language):
    session=profile/"FreeShow-GPUI"
    session.mkdir()
    (session/"language.txt").write_text(language)
    start=time.monotonic()
    timings={}
    with (OUT/("startup-"+language+".log")).open("wb") as log:
        process=subprocess.Popen([binary],env={**os.environ,"XDG_DATA_HOME":str(profile),
            "FREESHOW_FRAME_PROBE":"1"},stdout=log,stderr=subprocess.STDOUT)
        try:
            def title():
                if process.poll() is not None:
                    raise RuntimeError("Operator exited before rendering")
                return window("FreeShow GPUI") or window("FreeShow GPUI - Frame ready")
            desk=wait_for(title)
            timings["title_ms"]=round(1000*(time.monotonic()-start))
            wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            timings["callback_ms"]=round(1000*(time.monotonic()-start))
            def visible():
                screen=grab(desk,"startup-"+language)
                # A blank OS window can already have its title. Check for the
                # FreeShow wordmark and the selected slide's pink border.
                def pink(region):
                    pixels=screen.crop(region)
                    return sum(r>160 and g<90 and b>80 for r,g,b in
                        (pixels.get_flattened_data() if hasattr(pixels,"get_flattened_data") else pixels.getdata()))
                return pink((0,20,244,80))>120 and pink((238,78,470,240))>70
            wait_for(visible)
            timings["capture_ms"]=round(1000*(time.monotonic()-start))
            send("Alt_L+F4")
            if process.wait(timeout=12):
                raise RuntimeError("Operator exited abnormally")
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
        return timings

if __name__=="__main__":
    result={}
    for code in ["en","es"]:
        with tempfile.TemporaryDirectory() as profile:
            result[code]=measure(Path(sys.argv[2]).resolve(),Path(profile),code)
        print(code,result[code],flush=True)
    (OUT/"startup.json").write_text(json.dumps(result,indent=2))
