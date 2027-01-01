"""Test the Shows drawer against a local library and immutable saved service."""
from pathlib import Path
import json
import os
import subprocess
import sys
import time
import tempfile
from panes import drag
from selection import fixture, click
from startup import close_window
from visual import OUT, grab, send, wait_for, window, x, display


def exercise(binary, folder):
    path = folder / "current.fsproject"
    fixture(path)
    initial = json.loads(path.read_text())
    sample = initial["shows"][0]["data"]
    initial["shows"].append(dict(key="other", data={**sample, "name":"Second"}))
    path.write_text(json.dumps(initial))
    profile = folder / "FreeShow-GPUI"
    source = profile / "catalog" / ("1"*32)
    source.mkdir(parents=True)
    entries=[]
    for n,name in enumerate(["Welcome", "Walk home", "Community", "Confidential", "Archive"]):
        key=f"record{n}"
        token=f"{n:032x}"
        author=["Robin", "Casey", "Toni", "Alex", "Bill"][n]
        show={**sample,"name":name,"meta":dict(author=author),"private":n==3}
        (source/(token+".show")).write_text(json.dumps([key, show]))
        entries.append(dict(key=key,file=token,title=name,category="",author=author,
                            count=8,private=n==3,archived=n==4,locked=False,favorite=False,
                            search=(name+" "+author+" opening").lower()))
    index=dict(name="Meetings",source=str(folder),entries=entries,categories={},plans=[],warnings=[],skipped=0)
    (source/"index.json").write_text(json.dumps(index))
    (source/"references.json").write_text("{}")
    (source/"label.json").write_text('"Meetings"')
    shelf=profile/"shelf"
    shelf.mkdir()
    key="5"*32
    (shelf/"index.json").write_text(json.dumps(dict(revision=0,items={key:dict(name="Other day",parent="",count=1,date="")})))
    saved=shelf/(key+".fsproject")
    saved.write_text(json.dumps(dict(name="Other day",shows=[dict(key="custom",data={**sample,"name":"From history"})])))
    original={p:p.read_bytes() for p in [path,saved,*source.iterdir()]}
    session=profile/"session.json"
    def names():
        records=json.loads(session.read_text())["shows"]
        assert len({s["key"] for s in records})==len(records)
        return [s["data"]["name"] for s in records]
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"show-sources.log").open("wb") as log:
        app=subprocess.Popen([binary,path],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            wait_for(session.exists)
            time.sleep(1.1)
            x.XSetInputFocus(display,int(desk,16),2,0)
            x.XFlush(display)
            base=["Morning meeting","Second"]
            assert names()==base
            send("Home")
            send("Control_L+f")
            time.sleep(.6)
            def shot(label):
                return grab(desk,"source-"+label)
            width,height=shot("current").size
            def tap(x,y,*mods):
                click(desk,(x,y),mods)
            def item(n):
                return (126,height-114+32*n)
            tap(53,height-150)
            time.sleep(.8)
            shot("all")
            tap(*item(0))
            tap(*item(1),"Shift_L")
            shot("selected")
            drag(desk,item(1),(76,156))
            time.sleep(1)
            shot("insert")
            wait_for(lambda:names()==[base[0],"Welcome","Walk home",base[1]])
            send("Control_L+z")
            wait_for(lambda:names()==base)
            send("Control_L+f")
            for key in "toni":
                send(key)
            time.sleep(.7)
            shot("search")
            send("Down")
            time.sleep(.3)
            shot("key-selection")
            send("Return")
            wait_for(lambda:names()==base+["Community"])
            send("Control_L+z")
            wait_for(lambda:names()==base)
            tap(92,126,"Control_L")
            tap(92,156,"Shift_L")
            time.sleep(1)
            shot("to-copy")
            send("Control_L+c")
            time.sleep(.5)
            shot("copied")
            tap(14,95)
            time.sleep(.8)
            tap(225,267)
            time.sleep(.6)
            shot("other")
            tap(171,341)
            time.sleep(.6)
            shot("other-shows")
            assert names()==base
            tap(width-46,height-114)
            wait_for(lambda:names()==base+["From history"])
            send("Control_L+z")
            wait_for(lambda:names()==base)
            tap(14,95)
            time.sleep(.7)
            tap(72,267)
            wait_for(lambda:names()==["From history"])
            send("Control_L+f")
            time.sleep(.7)
            shot("destination")
            tap(222,height-150)
            time.sleep(.7)
            shot("clipboard")
            tap(*item(0))
            tap(*item(1),"Shift_L")
            shot("paste")
            drag(desk,item(1),(70,126))
            time.sleep(1)
            shot("pasted")
            wait_for(lambda:names()==base+["From history"])
            send("Control_L+z")
            wait_for(lambda:names()==["From history"])
            send("Control_L+Shift_L+z")
            wait_for(lambda:names()==base+["From history"])
            print("Imported library selection, saved project, clipboard across projects and isolated undo/redo passed")
            close_window(desk)
            assert app.wait(timeout=15)==0
            assert all(p.read_bytes()==data for p,data in original.items())
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

with tempfile.TemporaryDirectory() as folder:
    exercise(Path(sys.argv[2]).resolve(),Path(folder))
