"""Native chart geometry and color checks. Run inside isolated Xvfb."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from visual import OUT, grab, send, wait_for, window
from startup import close_window

def exercise(binary, private):
    names=["bar","line","pie","ring","single","no-data","signed"]
    slides={}
    for name in names:
        kind="pie" if name in ("ring","single","no-data") else ("bar" if name=="signed" else name)
        values=[50,30,20]
        if name=="single": values=[100]
        if name=="no-data": values=[0,0,0]
        if name=="signed": values=[50,-30,20]
        grid=[["Label","Value","Color"]]+list(zip(["East","North","West"],values,["#ff2233","#22ee88","#2288ff"]))
        chart=dict(type=kind,data=json.dumps(grid),holeSize=55 if name=="ring" else 0)
        slides[name]=dict(group=name,items=[dict(type="chart",chart=chart,
                    style="left:160px;top:90px;width:1600px;height:900px;")],notes="PRIVATE")
    path=private/"charts.show"
    path.write_text(json.dumps(["charts",dict(name="Enrollment",slides=slides,
        settings=dict(activeLayout="main"),layouts=dict(main=dict(name="Results",
        slides=[dict(id=name,transition=dict(type="none")) for name in names])))]))
    with (OUT/"charts.log").open("wb") as log:
        app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(private)},
                             stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI"))
            wait_for(lambda:(private/"FreeShow-GPUI/session.json").exists())
            time.sleep(1)
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(.9)
            # Compare actual coverage. A stale take, swapped wedge or opaque
            # ring center must fail even if labels are still readable.
            for i,name in enumerate(names):
                if i: send("Right")
                def sampled():
                    shot=grab(audience,"chart-"+name)
                    hist=shot.getcolors(2**22)
                    red,green,blue=[sum(n for n,p in hist if max(abs(a-b) for a,b in zip(p,want))<8)
                                    for want in [(255,34,51),(34,238,136),(34,136,255)]]
                    x,y=shot.width//2,round(shot.height*.472)
                    dark=max(shot.getpixel((x,y)))<80
                    if name=="single":
                        return red>6000 and green==blue==0
                    if min(red,green,blue)<12:
                        return False
                    if name=="line": return max(red,green,blue)<1000
                    if name=="no-data": return red>1500 and max(red,green,blue)<1.1*min(red,green,blue)
                    if not (red>green>blue and 2.15<red/blue<2.9): return False
                    if name in ("bar","signed"):
                        at=shot.getpixel((x,round(shot.height*.455)))
                        return (at[1]>190 and at[0]<100)==(name=="bar")
                    return dark==(name=="ring") and shot.getpixel((round(shot.width*.64), y))[0]>190
                wait_for(sampled)
                print("Verified",name,flush=True)
            send("period")
            wait_for(lambda:max(b for _,b in grab(audience,"chart-clear").getextrema())==0)
            close_window(desk)
            assert app.wait(timeout=15)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[2]).resolve(),Path(tmp))
