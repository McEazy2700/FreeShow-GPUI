"""Stress an isolated Linux desktop with a large repeated arrangement."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from visual import OUT, grab, item, send, wait_for, window
from startup import close_window

def sample(pid):
    info=Path(f"/proc/{pid}/status").read_text().splitlines()
    return {s.split(":")[0]:int(s.split()[1]) for s in info
            if s.startswith(("VmRSS:","VmHWM:","Threads:"))}

def exercise(binary, private, cycles):
    count=5000
    slides={key:dict(group=key,items=[item(word,size=126)],notes="PRIVATE")
            for key,word in zip("abc",["WELCOME","SPEAKER","CLOSING"])}
    order=[dict(id="abc"[i%3],transition=dict(type="none")) for i in range(count)]
    path=private/"large.show"
    path.write_text(json.dumps(["soak",dict(name="Rehearsal",slides=slides,
        settings=dict(activeLayout="main"),layouts=dict(main=dict(name="Full order",slides=order)))]))
    start=time.monotonic()
    with (OUT/"soak.log").open("wb") as log:
        app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(private)},
                             stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI"))
            wait_for(lambda:(private/"FreeShow-GPUI/session.json").exists())
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            def verify(label,word):
                def found():
                    grab(audience,label)
                    text=subprocess.check_output(["tesseract",str(OUT/(label+".png")),
                        "stdout","--psm","6"],text=True,stderr=subprocess.DEVNULL).upper()
                    assert "PRIVATE" not in text, "Private notes escaped"
                    return word in text
                wait_for(found)
            verify("soak-first","WELCOME")
            samples=[sample(app.pid)]
            # Every block finishes on a different reference at opposite ends
            # of the arrangement, so ignoring all navigation cannot pass.
            for i in range(cycles):
                send("End" if i%2==0 else "Home")
                for _ in range(4):
                    send("Left" if i%2==0 else "Right")
                verify("soak-end" if i%2==0 else "soak-start","WELCOME" if i%2==0 else "SPEAKER")
                samples.append(sample(app.pid))
                print(i+1,samples[-1],flush=True)
            send("period")
            wait_for(lambda:max(b for _,b in grab(audience,"soak-clear").getextrema())==0)
            close_window(desk)
            assert app.wait(timeout=15)==0
            result=dict(layout_references=count,keys=cycles*5,seconds=round(time.monotonic()-start,2),
                        memory_unit="KiB",samples=samples)
            (OUT/"soak.json").write_text(json.dumps(result,indent=2))
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[2]).resolve(),Path(tmp),int(sys.argv[3]) if len(sys.argv)>3 else 20)
