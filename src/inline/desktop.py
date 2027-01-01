"""Drive GPUI inline text selectors and verify saved span boundaries on private Xvfb."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time

sys.path.insert(0,str(Path(__file__).resolve().parents[2]/"scripts"))
from visual import OUT, grab, send, item, wait_for, window
from selection import click
from startup import close_window


def test(binary,folder):
    project=folder/"text.fsproject"
    slide=dict(group="Test",items=[item("Plain MARK",size=102)])
    layout=dict(name="Main",slides=[dict(id="one",transition=dict(type="none"))])
    doc=dict(name="Formatting",slides=dict(one=slide),layouts=dict(main=layout),settings=dict(activeLayout="main"))
    project.write_text(json.dumps(dict(name="Text",cols=4,shows=[dict(key="demo",data=doc)])))
    with (OUT/"formatting.log").open("wb") as log:
        app=subprocess.Popen([binary, project],stdout=log,stderr=log,env=dict(os.environ,
            FREESHOW_FRAME_PROBE="1",XDG_DATA_HOME=str(folder)))
        try:
            desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            saved=folder/"FreeShow-GPUI/session.json"
            wait_for(lambda:saved.is_file())
            time.sleep(1.4)
            def hit(x,y,label=None):
                click(desk,(x,y))
                if label:
                    time.sleep(.6)
                    grab(desk,"format-"+label)
            hit(353,126)
            send("2")
            time.sleep(1)
            edit=grab(desk,"format-edit")
            assert edit.size==(1260,760),edit.size
            hit(375,470)
            send("End")
            for _ in range(4):
                send("Shift_L+Left")
            hit(1195,550,"fonts")
            for ch in "dejavu":
                send(ch)
            time.sleep(.6)
            grab(desk,"format-search")
            hit(1115,620,"selected")
            hit(1215,478,"colors")
            hit(1050,636,"picker")
            hit(1100,481,"applied")
            hit(939,700,"saved")
            def read():
                try:
                    source=json.loads(saved.read_text())["shows"][0]["data"]["slides"]["one"]
                    runs=source["items"][0]["lines"][0]["text"]
                    if len(runs)==2 and "background-color:" in runs[1]["style"]:
                        return runs
                except (KeyError,IndexError):
                    pass
            runs=wait_for(read)
            assert [r["value"] for r in runs]==["Plain ","MARK"]
            a,b=[r["style"] for r in runs]
            assert "font-family:" not in a and "background-color:" not in a
            assert "font-family:DejaVu" in b
            hit(451,56)
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            color=b.split("background-color:#",1)[1][:6]
            rgb=tuple(bytes.fromhex(color))
            def check():
                shot=grab(audience,"format-live")
                colors=shot.getcolors(shot.width*shot.height)
                return any(n>600 and all(abs(x-y)<=3 for x,y in zip(c,rgb)) for n,c in colors)
            wait_for(check)
            print("Installed font search, selection, saved runs and projected highlight",color,flush=True)
            close_window(desk)
            assert app.wait(timeout=12)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        test(Path(sys.argv[2]).resolve(),Path(folder))
