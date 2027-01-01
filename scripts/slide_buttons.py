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
            last = None
            def capture():
                nonlocal last
                im=grab(desk, "buttons-"+name)
                x,y=point(im) if callable(point) else point
                last = (im.size,(x,y),im.getpixel((x,y)),sorted(im.getcolors(2**20),reverse=True)[:5])
                return im if all(abs(c-v)<4 for c,v in zip(im.getpixel((x,y)),expected)) else None
            try:
                return wait_for(capture)
            except RuntimeError:
                raise RuntimeError(f"buttons-{name} expected {expected} observed {last}") from None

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
        # Font metrics affect line wrapping and move both rows vertically.
        # Find the highlighted row, then the two pink arming controls, and
        # only click the right-hand control after identifying both.
        def bounds(name, rgb, width, height):
            def locate():
                im = grab(win, "buttons-"+name)
                left, top = 225, 118
                body = im.crop((left, top, im.width-252, 365))
                from PIL import ImageChops
                from PIL import Image
                diff = ImageChops.difference(body, Image.new("RGB", body.size, rgb))
                r, g, b = diff.split()
                mask = ImageChops.lighter(ImageChops.lighter(r, g), b).point(
                    lambda i: 255 if i == 0 else 0)
                area = mask.getbbox()
                if not area:
                    return None
                x1, y1, x2, y2 = area
                if x2-x1 < width or abs(y2-y1-height)>2:
                    return None
                if name == "review":
                    columns = mask.crop(area).getprojection()[0]
                    gaps = [i for i, value in enumerate(columns) if not value]
                    if not gaps or len(gaps)>16 or min(gaps)<65 or len(columns)-max(gaps)<75:
                        return None
                    x1 += max(gaps)+1
                return (left+x1, top+(y1+y2)//2, left+x2)
            try:
                return wait_for(locate)
            except RuntimeError as err:
                raise RuntimeError("Cannot identify buttons-"+name) from err

        _, y, right = bounds("actions", (36,40,50), 500, 36)
        click(win, (right-32, y))
        left, y, right = bounds("review", (157,20,93), 160, 28)
        click(win, ((left+right)//2, y))
        _, _, right = bounds("armed", (156,37,66), 85, 28)
        click(win, (right-28, 106))
        time.sleep(.7)
        send("Home")
        send("Control_L+o")
        audience=wait_for(lambda:window("FreeShow • Output"))
        green=(29,116,94)
        purple=(60,37,91)
        # Sample inside the filled panel and away from font-dependent glyphs,
        # and inside the background away from the window border or letterbox.
        point=lambda im:(im.width//8,im.height//3)
        bg=lambda im:(im.width//2, im.height//6)
        def step(label,part):
            focus(audience)
            view=at(audience,point,green,label+"-ready")
            at(audience,bg,(23,51,89),label+"-settled")
            time.sleep(.6)
            click(audience,(int(view.width*part),view.height//2))

            at(audience,bg,purple,label+"-advanced")
            focus(win)
            send("Home")
        step("press",.25)
        step("release",.75)
        focus(audience)
        at(audience,point,green,"return")
        # The background transition has its own clock. Wait until it finishes
        # before comparing entire frames across lock and unlock.
        blue=(23,51,89)
        view=at(audience,bg,blue,"return-background")
        time.sleep(.5)
        view=grab(audience,"buttons-settled")
        assert view.getpixel(bg(view))==blue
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
