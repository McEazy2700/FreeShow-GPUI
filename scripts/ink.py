"""Exercise native freehand input, undo, redo and lock across two windows."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import time
from visual import OUT, grab, wait_for, window, send
from panes import drag
from startup import close_window

def inspect(binary,folder):
    from startup import existing_operator
    existing_operator(folder)
    env={**os.environ,"XDG_DATA_HOME":str(folder),"FREESHOW_FRAME_PROBE":"1"}
    with (OUT/"ink.log").open("wb") as log:
        p=subprocess.Popen([binary],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            operator=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
            time.sleep(.9)
            send("Home")
            send("Control_L+o")
            screen=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(1.1)
            send("4")
            def ready():
                shot=grab(operator,"ink-tools")
                # Wait for the selected Draw tab to paint before dragging.
                y=33
                return shot if shot.getpixel((round(shot.width*.568),y))==(25,25,35) else None
            ui=wait_for(ready)
            def stroke(a,b):
                def at(x,y):
                    return (round(x*ui.width),round(y*ui.height))
                drag(operator,at(*a),at(*b))
            def sample(name):
                shot=grab(screen,name)
                return shot,sum(r>222 and 18<g<82 and 61<b<128 for r,g,b in
                    (shot.get_flattened_data() if hasattr(shot,"get_flattened_data") else shot.getdata()))
            def changed(name,visible):
                def test():
                    picture,amount=sample(name)
                    if not visible:
                        return picture if amount==0 else None
                    # The compositor can present a partial stroke between
                    # the midpoint and release. Require both ends to paint.
                    if amount>250:
                        edge=picture.crop((int(picture.width*.55),0,picture.width,picture.height))
                        pixels=edge.get_flattened_data() if hasattr(edge,"get_flattened_data") else edge.getdata()
                        if any(r>222 and 18<g<82 and 61<b<128 for r,g,b in pixels):
                            return picture
                    return None
                return wait_for(test)
            clean=changed("ink-before",False)
            stroke((.256,.41),(.491,.49))
            ink=changed("ink-after",True)
            grab(operator,"ink-operator")
            send("Control_L+z")
            undone=changed("ink-undo",False)
            assert undone.tobytes()==clean.tobytes(),"Undo altered the underlying slide"
            send("Control_L+y")
            restored=changed("ink-redo",True)
            assert restored.tobytes()==ink.tobytes(),"Redo did not restore the original drawing"
            send("l")
            stroke((.27,.50),(.48,.39))
            time.sleep(.8)
            assert grab(screen,"ink-locked").tobytes()==ink.tobytes(),"Drawing changed under lock"
            send("l")
            close_window(operator)
            assert p.wait(timeout=15)==0
            print("Native pen, undo, redo and output lock passed.",flush=True)
        finally:
            if p.poll() is None:
                if window("FreeShow GPUI - Frame ready"):
                    grab(operator,"ink-final")
                p.terminate()
                p.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as folder:
        inspect(Path(sys.argv[2]).resolve(),Path(folder))
