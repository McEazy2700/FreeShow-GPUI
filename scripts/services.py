"""Check an offline Planning Center plan via a private GTK picker on Xvfb."""
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from selection import click
from startup import close_window
from text_feeds import picker
from visual import OUT, display, grab, wait_for, window, x, xt, send

def run(binary,folder):
    from startup import existing_operator
    existing_operator(folder)
    source=folder/"Services.json"
    plan={"attributes":{"title":"Weekend","sort_date":"2026-07-05T15:00:00Z"}}
    items=[("Opening","header"),("Welcome","item"),("Reading","item"),("Closing video","media")]
    data=[dict(type="Item",id=str(i+1),attributes=dict(item_type=kind,title=title,sequence=i,length=92,
             description="Private draft description")) for i,(title,kind) in enumerate(items)]
    source.write_text(json.dumps(dict(plan=plan,data=data)))
    with picker([source],"Open plan items JSON") as (bus,chosen), (OUT/"services.log").open("wb") as log:
        env=dict(os.environ,XDG_DATA_HOME=str(folder),XDG_CONFIG_HOME=str(folder/"config"),
                 DBUS_SESSION_BUS_ADDRESS=bus,FREESHOW_FRAME_PROBE="1")
        proc=subprocess.Popen([binary],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(1.3)
            x.XSetInputFocus(display,int(desk,16),2,0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("5")
            time.sleep(.8)
            settings=grab(desk,"services-settings")
            dy=settings.height-760
            # Settings rows change as tools are added. Locate the visible
            # Services label rather than relying on the number of rows.
            def services_row():
                shot=grab(desk,"services-settings")
                left=shot.width//2-190
                crop=shot.crop((left,201,left+380,491)).convert("L")
                crop.resize((760,580)).point(lambda v:255-v).save(OUT/"services-options.png")
                data=subprocess.check_output([
                    "tesseract",str(OUT/"services-options.png"),"stdout","--psm","6","tsv"
                ],text=True,stderr=subprocess.DEVNULL)
                for row in data.splitlines():
                    cells=row.split("\t")
                    if len(cells)==12 and cells[-1].lower()=="services":
                        return shot.width//2,201+int(cells[7])//2+int(cells[9])//4
            click(desk,wait_for(services_row))
            time.sleep(.8)
            grab(desk,"services-start")
            click(desk,(465,291+dy))
            wait_for(lambda:chosen==[source])
            xt.XTestFakeMotionEvent(display,0,185,550,0)
            x.XFlush(display)
            def locate():
                frame=grab(desk,"services-review")
                mask=frame.crop((402,176,670,440))
                for y in range(mask.height):
                    if sum(mask.getpixel((i,y))==(134,49,85) for i in range(0,mask.width,3))>20:
                        return y+190
            pos=wait_for(locate)
            click(desk,(307,pos))
            time.sleep(.7)
            grab(desk,"services-matched")
            click(desk,(482,pos))
            session=folder/"FreeShow-GPUI/session.json"
            def saved():
                if not session.exists():return
                state=json.loads(session.read_text())
                if state.get("date")=="2026-07-05":return state
            result=wait_for(saved)
            assert len(result["shows"])==3 and "Private draft description" not in session.read_text()
            assert result["shows"][2]["data"]["gpuiPlaceholder"] is True
            assert all(not s["data"].get("gpuiPlaceholder") for s in result["shows"][:2])
            time.sleep(.5)
            grab(desk,"services-copy")
            send("Control_L+z")
            wait_for(lambda:len(json.loads(session.read_text())["shows"])==5)
            print("Verified offline order, local matches, media placeholder, private field exclusion and Undo",flush=True)
            close_window(desk)
            assert proc.wait(timeout=15)==0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(),Path(folder))
