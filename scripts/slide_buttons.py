"""Real X11 audience click actions. Requires a private virtual display."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from selection import click, fixture
from startup import close_window
from visual import display, grab, item, send, wait_for, window, x


def exercise(folder, binary):
    project = folder/"buttons.fsproject"
    fixture(project)
    doc = json.loads(project.read_text())
    show = doc["shows"][0]["data"]
    boxes = []
    for edge, label, left in [("press", "Press here", 80), ("release", "Click here", 1040)]:
        box = item(label, size=100, box=(left, 290, 800, 500))
        box["style"] += ";background-color:#1d745e;"
        box["button"] = {edge: "forward"}
        boxes.append(box)
    show["slides"]["Doors"]["items"] = boxes
    doc["interchange_data"] = dict(manifest=dict(project=dict(id="main"),
        actions=dict(forward=dict(name="Move forward", triggers=["next_slide"]))))
    project.write_text(json.dumps(doc))
    env = dict(os.environ, XDG_DATA_HOME=str(folder), FREESHOW_FRAME_PROBE="1")
    app = subprocess.Popen([binary, project], env=env)
    try:
        win = wait_for(lambda:window("FreeShow GPUI - Frame ready"))
        time.sleep(1)
        def focus(desk):
            x.XRaiseWindow(display,int(desk,16))
            x.XSetInputFocus(display,int(desk,16),2,0)
            x.XFlush(display)
            time.sleep(.3)
        focus(win)
        send("Home")
        send("Control_L+8")
        time.sleep(1)
        def at(desk, point, expected, name):
            def capture():
                im=grab(desk, "buttons-"+name)
                x,y=point(im) if callable(point) else point
                return im if all(abs(c-v)<4 for c,v in zip(im.getpixel((x,y)),expected)) else None
            return wait_for(capture)

        def drawer():
            frame=grab(win, "buttons-drawer")
            # Confirm the Actions icon and label before sending the pointer.
            area=frame.crop((9,frame.height-119,102,frame.height-95))
            colors=area.getcolors(65536)
            if sum(n for n,c in colors if c==(240,0,140))<6:
                return None
            return frame if sum(n for n,c in colors if min(c)>170)>54 else None
        shot=wait_for(drawer)
        assert shot.size in {(1260,760),(1248,748)}
        click(win,(52,shot.height-106))
        at(win,(545,251),(36,40,50),"actions")
        click(win,(960,250))
        at(win,(569,286),(157,20,93),"review")
        click(win,(612,295))
        time.sleep(.6)
        grab(win,"buttons-armed")
        click(win,(976,106))
        time.sleep(.7)
        send("Home")
        send("Control_L+o")
        audience=wait_for(lambda:window("FreeShow • Output"))
        green=(29,116,94)
        purple=(60,37,91)
        point=lambda im:(im.width//8,im.height//2)
        def step(label,part):
            focus(audience)
            view=at(audience,point,green,label+"-ready")
            at(audience,(16,16),(23,51,89),label+"-settled")
            time.sleep(.6)
            click(audience,(int(view.width*part),view.height//2))

            at(audience,point,purple,label+"-advanced")
            focus(win)
            send("Home")
        step("press",.25)
        step("release",.75)
        at(audience,point,green,"return")
        # The background transition has its own clock. Wait until it finishes
        # before comparing entire frames across lock and unlock.
        blue=(23,51,89)
        view=at(audience,(16,16),blue,"return-background")
        time.sleep(.5)
        view=grab(audience,"buttons-settled")
        assert view.getpixel((16,16))==blue
        focus(win)
        send("l")
        time.sleep(.5)
        focus(audience)
        click(audience,(view.width//4,view.height//2))
        time.sleep(.5)
        held=grab(audience,"buttons-locked")
        assert held.tobytes()==view.tobytes()
        focus(win)
        send("l")
        time.sleep(.4)
        focus(audience)
        click(audience,(view.width//4,view.height//2))
        time.sleep(.5)
        assert grab(audience,"buttons-disarmed").tobytes()==held.tobytes()
        print("Verified real output press, release, lock and disarm", flush=True)
        focus(win)
        close_window(win)
        assert app.wait(timeout=10) == 0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        exercise(Path(temp), sys.argv[2])
