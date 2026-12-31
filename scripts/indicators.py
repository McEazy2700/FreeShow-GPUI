"""Check live item geometry and navigation in an isolated native rehearsal."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
from visual import OUT, grab, send, wait_for, window
from startup import close_window

def style(x,y,w,h,n=100,color="#ffffff"):
    return f"left:{x}px;top:{y}px;width:{w}px;height:{h}px;font-size:{n}px;color:{color};"

def fixture(path):
    slides={}
    for i,name in enumerate(["Doors","Opening","Reading","Closing"]):
        cfg=dict(type="counter",start=600,end=0,value=150*(i+1),showHours=False)
        def tracker(kind,y,h,n):
            return dict(type="slide_tracker",tracker=dict(type=kind,accent="#f70877"),
                        style=style(160,y,1600,h,n))
        slides[name]=dict(group=name,notes="PRIVATE",items=[
            tracker("group",80,136,74),
            dict(type="timer",timer=dict(cfg,viewType="circle",circleMask=True),style=style(180,300,480,480,100,"#28dfa4")),
            dict(type="timer",timer=cfg,style=style(800,345,860,280,210)),
            dict(type="timer",timer=dict(cfg,viewType="line"),style=style(820,650,840,54,100,"#28dfa4")),
            tracker("number",777,128,97),tracker("bar",940,42,70)])
    path.write_text(json.dumps(["indicators",dict(name="Rehearsal",slides=slides,
         settings=dict(activeLayout="main"),layouts=dict(main=dict(name="Service",
         slides=[dict(id=k,transition=dict(type="none")) for k in slides])))]))

def run(binary,tmp):
    path=tmp/"Indicators.show"
    fixture(path)
    with (OUT/"indicators.log").open("wb") as log:
        app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(tmp)},stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI"))
            wait_for(lambda:(tmp/"FreeShow-GPUI/session.json").exists())
            time.sleep(1)
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(.9)
            for i in range(4):
                if i: send("Right")
                def ready():
                    pic=grab(audience,"indicators-"+str(i+1))
                    def line(x,y,length):
                        return [pic.getpixel((round((x+length*j/100)*pic.width/1920),round(y*pic.height/1080))) for j in range(100)]
                    red=sum(r>190 and g<65 for r,g,b in line(160,960,1600))
                    green=sum(g>185 and r<100 for r,g,b in line(820,675,840))
                    target=25*(i+1)
                    return abs(red-target)<3 and abs(green-target)<3
                wait_for(ready)
                print("Verified",i+1,flush=True)
            close_window(desk)
            assert app.wait(timeout=15)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(),Path(tmp))
