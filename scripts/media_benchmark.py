"""Paired Linux media drawer benchmark. Run only on a dedicated X11 display."""
import ctypes as c
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile
import time
from PIL import Image
from startup import close_window
from visual import OUT, display, window, wait_for, x, xt

# The Xvfb test uses 24-bit TrueColor. Read one window pixel per poll to
# measure actual thumbnail paint without writing full screenshots to disk.
x.XGetImage.restype=c.c_void_p
x.XGetPixel.restype=c.c_ulong
def pixel(handle,xpos,ypos):
    data=x.XGetImage(display,c.c_ulong(int(handle,16)),xpos,ypos,1,1,c.c_ulong(-1),2)
    assert data
    try:
        return x.XGetPixel(c.c_void_p(data),0,0)&0xffffff
    finally:
        x.XDestroyImage(c.c_void_p(data))

def toggle():
    keys=[x.XKeysymToKeycode(display,x.XStringToKeysym(k)) for k in (b"Control_L",b"2")]
    for k in keys: xt.XTestFakeKeyEvent(display,k,1,0)
    for k in reversed(keys): xt.XTestFakeKeyEvent(display,k,0,0)
    x.XFlush(display)

def rss(proc):
    for line in Path(f"/proc/{proc.pid}/status").read_text().splitlines():
        if line.startswith("VmRSS:"):return int(line.split()[1])

def run(app,root,count):
    tile=root/"Bench.png"
    Image.new("RGB",(180,100),"#19eeaa").save(tile)
    path=root/"test.fsproject"
    show=dict(name="Lobby",settings=dict(activeLayout="l"),slides={"a":dict(group="Intro",items=[])},
        layouts={"l":dict(name="Main",slides=[dict(id="a")])})
    path.write_text(json.dumps(dict(name="Local",shows=[dict(key="s",data=show)],media=[str(tile)]*count)))
    env={**os.environ,"XDG_DATA_HOME":str(root),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"measure.log").open("ab") as log:
        proc=subprocess.Popen([app,path],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            win=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            wait_for(lambda:(root/"FreeShow-GPUI/session.json").exists())
            import re
            info=subprocess.check_output(["xwininfo","-id",win],text=True)
            height=int(re.search(r"Height: (\d+)",info)[1])
            def visible():
                return pixel(win,69,height-75)==0x19eeaa
            def time_toggle(opening):
                start=time.perf_counter()
                toggle()
                while visible()!=opening:
                    if time.perf_counter()-start>30: raise RuntimeError("No expected change")
                    time.sleep(.004)
                return round((time.perf_counter()-start)*1000,2)
            time.sleep(.8)
            assert not visible()
            base=rss(proc)
            cold=time_toggle(True)
            time.sleep(.55)
            opened=rss(proc)
            warm=[]
            for _ in range(5):
                time_toggle(False)
                time.sleep(.32)
                warm.append(time_toggle(True))
                time.sleep(.36)
            held=rss(proc)
            close_window(win)
            assert proc.wait(timeout=15)==0
            result=dict(build=Path(app).name,rows=count,first_ms=cold,warm_ms=warm,
                        median_warm_ms=median(warm),rss_kib=[base,opened,held])
            print(json.dumps(result),flush=True)
            return result
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

if __name__=="__main__":
    apps=sys.argv[2:4]
    results=[]
    for n in range(int(sys.argv[4])):
        for binary in (apps if n%2==0 else apps[::-1]):
            with tempfile.TemporaryDirectory() as root:
                results.append(run(binary,Path(root),int(sys.argv[5])))
            (OUT/"media.json").write_text(json.dumps(results,indent=2)+"\n")
