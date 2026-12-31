"""Require a clean launch output and review replacements using mouse and keyboard."""
from visual import OUT,grab,window,wait_for,send,item
from panes import drag
from startup import close_window
import os,tempfile,subprocess,time,sys,json
from pathlib import Path
with tempfile.TemporaryDirectory() as td:
    folder=Path(td)
    doc=dict(name="Briefing",settings={"activeLayout":"plan"},slides={"one":{"group":"Intro","items":[item("Welcome team")]}, "two":{"group":"Closing","items":[item("Thank you team")]}},
        layouts={"plan":{"name":"Main","slides":[{"id":i,"transition":{"type":"none"}} for i in ["one","two","one"]]}})
    project=folder/"cue.fsproject"
    project.write_text(json.dumps(dict(name="Service",shows=[dict(key="intro",data=doc)])))
    p=subprocess.Popen([sys.argv[2],project],env={**os.environ,"XDG_DATA_HOME":td,"FREESHOW_FRAME_PROBE":"1"})
    try:
        operator=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
        time.sleep(1.1)
        def click(x,y):
            drag(operator,(x,y),(x,y))
        session=folder/"FreeShow-GPUI/session.json"
        wait_for(lambda:session.exists() and "Welcome team" in session.read_text())
        send("Control_L+o")
        audience=wait_for(lambda:window("FreeShow • Output"))
        time.sleep(1)
        assert max(b for _,b in grab(audience,"launch-blank").getextrema())==0
        send("Control_L+o")
        wait_for(lambda:not window("FreeShow • Output"))
        click(343,125)
        time.sleep(.5)
        send("Control_L+h")
        time.sleep(1)
        grab(operator,"review")
        click(337,174)
        for k in "team":send(k)
        click(337,212)
        for k in "everyone":send(k)
        click(304,315)
        time.sleep(1)
        grab(operator,"replace-plan")
        click(326,379)
        def saved():
            data=session.read_text()
            return "Welcome everyone" in data and "Thank you everyone" in data and "Welcome team" not in data
        wait_for(saved)
        send("Escape")
        send("Control_L+o")
        audience=wait_for(lambda:window("FreeShow • Output"))
        time.sleep(.85)
        def shows(name,word):
            grab(audience,name)
            result=subprocess.check_output(["tesseract",str(OUT/(name+".png")),"stdout","--psm","6"],
                                           text=True,stderr=subprocess.DEVNULL).upper()
            return word in result
        wait_for(lambda:shows("replace-held","TEAM"))
        send("End")
        wait_for(lambda:shows("replace-taken","EVERYONE"))
        send("Control_L+z")
        wait_for(lambda:"Welcome team" in session.read_text() and "Thank you team" in session.read_text())
        assert shows("replace-undo-held","EVERYONE")
        print("Verified sparse project, blank startup, linked replacement, held output, take and undo",flush=True)
        close_window(operator)
        assert p.wait(timeout=15)==0
    finally:
        if p.poll() is None:p.terminate();p.wait(timeout=5)
