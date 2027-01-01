"""Drag the operator splitters with real pointer events on an isolated X11 display."""
from pathlib import Path
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from visual import OUT, x, xt, display, window, grab, wait_for, send
from startup import close_window

def drag(win,a,b):
    info=subprocess.check_output(["xwininfo","-id",win],text=True)
    origin=[int(re.search(r"Absolute upper-left "+axis+r":\s+(-?\d+)",info)[1]) for axis in ("X","Y")]
    def move(point):
        xt.XTestFakeMotionEvent(display,0,origin[0]+point[0],origin[1]+point[1],0)
        x.XFlush(display)
        time.sleep(.16)
    move(a)
    xt.XTestFakeButtonEvent(display,1,1,0)
    move(tuple((x+y)//2 for x,y in zip(a,b)))
    move(b)
    xt.XTestFakeButtonEvent(display,1,0,0)
    x.XFlush(display)
    time.sleep(.4)

def check(binary,folder,reopen):
    from startup import existing_operator
    existing_operator(folder)
    with (OUT/"panes.log").open("ab") as log:
        app=subprocess.Popen([binary],env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"},stdout=log,stderr=subprocess.STDOUT)
        try:
            win=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            def painted():
                picture=grab(win,"panes-reopen" if reopen else "panes-initial")
                # The desktop may not yet have presented the first frame.
                return picture if picture.crop((0,0,230,80)).getextrema()[0][1]>180 else None
            initial=wait_for(painted)
            width,height=initial.size
            prefs=folder/"FreeShow-GPUI/view.json"
            def sizes():
                return json.loads(prefs.read_text())["panes"] if prefs.exists() else {}
            def drawer(label,size):
                shot=grab(win,label)
                edge=height-size
                return shot if shot.getpixel((15,edge-8))!=shot.getpixel((15,edge+11)) else None
            if not reopen:
                side=int(min(310,max(200,width*.193)))
                drag(win,(side,240),(side+40,240))
                wait_for(lambda:sizes().get("left")==side+40)
                drag(win,(width-side,220),(width-side-38,220))
                wait_for(lambda:sizes().get("right")==side+38)
                send("Control_L+f")
                wait_for(lambda:drawer("panes-open",212))
                drag(win,(60,height-212),(60,height-292))
                wait_for(lambda:sizes().get("tray")==292)
                wait_for(lambda:drawer("panes-resized",292))
            else:
                # The left pane should reach its configured width in an
                # otherwise unused portion of the service list.
                left=sizes()["left"]
                y=height-100
                assert initial.getpixel((left-12,y))!=initial.getpixel((left+12,y)), "Project edge was not restored"
                # Temporary collapse keeps the user's pane sizes intact.
                before=sizes()
                panel=initial.getpixel((left-12,y))
                def edge(label,visible):
                    shot=grab(win,label)
                    # With the sidebars hidden the two points can be on
                    # different pixels of a slide photo. Match the saved
                    # panel paint throughout its otherwise blank region.
                    present=all(shot.getpixel((i,y))==panel for i in range(12,left-8,13))
                    restored=present and shot.getpixel((left+12,y))!=panel
                    return shot if (restored if visible else not present) else None
                send("Control_L+t")
                wait_for(lambda:edge("panes-hidden",False))
                send("Control_L+t")
                wait_for(lambda:edge("panes-return",True))
                assert sizes()==before
                send("Control_L+f")
                wait_for(lambda:drawer("panes-restored",292))
            print(sizes(),flush=True)
            close_window(win)
            assert app.wait(timeout=12)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        for reopen in (False,True):
            check(Path(sys.argv[2]).resolve(),Path(tmp),reopen)
