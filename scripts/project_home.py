"""Saved project versions on a private X11 desktop. Use desktop-test.sh."""
from visual import OUT, ROOT, grab, wait_for, window
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
from startup import close_window
from selection import click, fixture

with tempfile.TemporaryDirectory() as data, (OUT/"project-home.log").open("wb") as log:
    profile=Path(data)/"FreeShow-GPUI"
    path=Path(data)/"current.fsproject"
    fixture(path)
    folder=profile/"shelf"
    folder.mkdir(parents=True)
    idx=folder/"index.json"
    items={}
    for i,(title,parent,size) in enumerate([
        ("Community",0,None),("Readings",1,None),("Morning",2,1),("Coast walk",1,1),("Evening service",0,1),("Training",0,1),("Volunteer day",0,1)
    ],1):
        key=f"{i:032x}"
        items[key]=dict(parent=f"{parent:032x}" if parent else "",name=title,date="2026-08-17" if size else "",count=size)
        if size:
            data_show=json.loads((ROOT/"tests/rehearsal"/("outing.show" if i==4 else "stories.show")).read_text())
            (folder/(key+".fsproject")).write_text(json.dumps(dict(name=title,cols=4,date="2026-08-17",shows=[dict(key=data_show[0],data=data_show[1])])))
    idx.write_text(json.dumps(dict(revision=0,items=items)))
    app=subprocess.Popen([Path(sys.argv[2]).resolve(),path],env={**os.environ,"XDG_DATA_HOME":data},stdout=log,stderr=log)
    try:
        desk=wait_for(lambda:window("FreeShow GPUI"))
        wait_for(lambda:(profile/"session.json").exists())
        time.sleep(1.4)
        project_key=f"{4:032x}"
        original=(folder/(project_key+".fsproject")).read_bytes()
        def meta():
            return json.loads(idx.read_text())["items"][project_key]
        def capture(name):
            return grab(desk,"project-"+name)
        def tap(x,y):
            click(desk,(x,y))
            time.sleep(.45)
        def opened():
            return json.loads((profile/"session.json").read_text())
        def assert_label(name,text):
            def check():
                shot=capture(name)
                left=shot.crop((0,80,244,716))
                p=OUT/("project-"+name+"-list.png")
                left.resize((left.width*2,left.height*2)).save(p)
                words=subprocess.check_output(["tesseract",str(p),"stdout","--psm","6"],text=True,stderr=subprocess.DEVNULL)
                return text in words.upper()
            wait_for(check)
        tap(14,95)
        assert_label("home","COMMUNITY")
        tap(66,267)
        tap(73,316)
        assert_label("folders","COAST")
        tap(229,410)
        capture("manage")
        tap(70,668)
        wait_for(lambda:meta().get("template"))
        tap(57,166)
        tap(228,271)
        tap(58,703)
        capture("confirmation")
        assert not meta().get("versions")
        tap(117,701)
        wait_for(lambda:len(meta().get("versions",[]))==1)
        head=meta()["head"]
        assert (folder/(project_key+".fsproject")).read_bytes()==original
        time.sleep(.4)
        tap(230,268)
        tap(162,700)
        capture("history")
        tap(35,701)
        wait_for(lambda:opened()["name"]=="Coast walk")
        assert meta()["head"]==head
        assert opened()["shows"][0]["data"]["name"]=="River walk"
        capture("review")
        tap(14,95)
        tap(57,166)
        tap(65,268)
        wait_for(lambda:meta().get("opens")==1)
        wait_for(lambda:opened()["shows"][0]["data"]["name"]=="Morning meeting")
        assert (folder/(project_key+".fsproject")).read_bytes()==original
        tap(14,95)
        tap(180,130)
        assert_label("recent","COAST")
        print("Project folders, template, protected update, historical review and current copy verified")
        close_window(desk)
        assert app.wait(timeout=15)==0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
