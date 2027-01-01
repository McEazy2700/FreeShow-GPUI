"""Move an image and a text panel as one selection, resize, apply and undo on private X11."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from PIL import Image
from visual import OUT, display, x, xt, window, wait_for, grab, send, item
from panes import drag
from startup import close_window

def marks(frame):
    # Distinct solid fills inside the 480x270 editor canvas.
    def bounds(channel):
        band=frame.crop((frame.width//2-250,110,frame.width//2+250,410))
        pix=band.load()
        keep=[(i,j) for j in range(band.height) for i in range(band.width)
              if pix[i,j][channel]>220 and pix[i,j][0]<35 and pix[i,j][3-channel]<60]
        if len(keep)<500:
            return None
        xs,ys=zip(*keep)
        return (min(xs)+frame.width//2-250,min(ys)+110,max(xs)+frame.width//2-250,max(ys)+110)
    return bounds(1),bounds(2)

def center(box):
    return ((box[0]+box[2])//2,(box[1]+box[3])//2)

def run(binary,folder):
    art=folder/"tile.png"
    Image.new("RGB",(240,240),(5,15,250)).save(art)
    panel=item("A",size=100,box=(160,160,400,400))
    panel["style"]+=";background-color:#00ff00;"
    tile=dict(type="media",src=str(art),style="left:800px;top:240px;width:400px;height:400px;")
    show=folder/"Selection.show"
    show.write_text(json.dumps(["test",dict(name="Selection",settings={"activeLayout":"plan"},
        slides={"one":{"group":"Test","items":[panel,tile]}},layouts={"plan":{"name":"Main","slides":[{"id":"one"}]}})]))
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"position.log").open("wb") as logs:
        proc=subprocess.Popen([binary,show],env=env,stdout=logs,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(1.1)
            drag(desk,(354,126),(354,126))
            send("2")
            time.sleep(1)
            # A delayed compositor can still show the intermediate pointer
            # position. Require the final geometry within the regular timeout.
            def settled(name, check):
                def sample():
                    pair = marks(grab(desk, "position-" + name))
                    if all(pair) and check(*pair):
                        return pair
                return wait_for(sample)

            green,blue=settled("initial",lambda a,b:True)
            print("Initial",green,blue,flush=True)
            assert green and blue
            ctrl=x.XKeysymToKeycode(display,x.XStringToKeysym(b"Control_L"))
            xt.XTestFakeKeyEvent(display,ctrl,1,0)
            try:
                drag(desk,center(blue),center(blue))
            finally:
                xt.XTestFakeKeyEvent(display,ctrl,0,0)
                x.XFlush(display)
            grab(desk,"position-selection")
            point=center(green)
            drag(desk,point,(point[0]+30,point[1]+40))
            a,b=settled("moved",lambda a,b:all(
                abs(new[0]-old[0]-30)<4 and abs(new[1]-old[1]-40)<4
                for new,old in zip((a,b),(green,blue))))
            print("Moved",a,b,flush=True)
            for new,old in zip((a,b),(green,blue)):
                assert abs(new[0]-old[0]-30)<4 and abs(new[1]-old[1]-40)<4
            handle=(b[2]-5,b[3]-5)
            drag(desk,handle,(handle[0]+52,handle[1]+20))
            c,d=settled("resized",lambda c,d:abs(d[2]-b[2]-52)<5)
            print("Resized",c,d,flush=True)
            assert abs(c[0]-a[0])<4 and abs(c[2]-a[2]-20)<5 and abs(d[2]-b[2]-52)<5
            # The canvas owns arrows. At 25% zoom a 10 px nudge is 2.5 screen pixels.
            send("Control_L+Right")
            time.sleep(.45)
            nudged=settled("nudge",lambda a,b:a[0]>c[0] and b[0]>d[0])
            for new,old in zip(nudged,(c,d)):
                assert 1<=new[0]-old[0]<=4 and abs(new[1]-old[1])<=1
            send("Control_L+z")
            time.sleep(.45)
            settled("draft-undo",lambda a,b:(a,b)==(c,d))
            # Align tops within the selection. Only the right-hand picture moves.
            assert d[1]-c[1]>15
            drag(desk,(1043,681),(1043,681))
            time.sleep(1.1)
            aligned=settled("aligned",lambda a,b:abs(a[1]-b[1])<3)
            print("Aligned",aligned,flush=True)
            assert aligned[0]==c
            assert abs(aligned[1][1]-c[1])<3 and aligned[1][0]==d[0]
            drag(desk,(939,700),(939,700))
            time.sleep(.6)
            applied=marks(grab(desk,"position-applied"))
            print("Applied",applied,flush=True)
            assert applied==aligned
            send("Control_L+z")
            time.sleep(.6)
            settled("undo",lambda a,b:(a,b)==(green,blue))
            close_window(desk)
            assert proc.wait(timeout=15)==0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(),Path(folder))
