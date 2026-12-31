"""Check a virtualized local media library using real presentation windows."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from PIL import Image
from panes import drag
from startup import close_window
from visual import OUT, grab, item, send, wait_for, window

def fixture(folder):
    files = []
    for i,color in enumerate(["#8236b7","#237e90","#d95453","#379665","#4943a6","#326287","#dc9446","#25778c"]):
        path = folder / f"Scene {i+1}.png"
        Image.new("RGB",(1200,675),color).save(path)
        files.append(str(path))
    last = folder / "Target.png"
    Image.new("RGB",(1024,576),(31,185,78)).save(last)
    files.extend([str(folder/f"Missing-{i}.png") for i in range(4991)])
    files.append(str(last))
    assert len(files)==5000
    show=dict(name="Meeting",settings=dict(activeLayout="layout"),media={},
              slides={s:dict(group=s,items=[item(s)]) for s in ["Welcome","Address"]},
              layouts={"layout":dict(name="Plan",slides=[dict(id=s,transition=dict(type="none")) for s in ["Welcome","Address"]])})
    src=folder/"large.fsproject"
    src.write_text(json.dumps(dict(name="Rehearsal",shows=[dict(key="s",data=show)],media=files)))
    return src,last

def exercise(root,binary):
    path,target=fixture(root)
    session=root/"FreeShow-GPUI/session.json"
    app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(root),"FREESHOW_FRAME_PROBE":"1"})
    try:
        desk=wait_for(lambda:window("FreeShow GPUI - Frame ready"))
        wait_for(session.exists)
        time.sleep(.8)
        send("End")
        time.sleep(.6)
        send("Control_L+2")
        time.sleep(.7)
        def contains_target(color,case):
            shot=grab(desk,case)
            region=shot.crop((0,shot.height-120,184,shot.height))
            return sum(n for n,rgb in region.getcolors(2**20) if sum(abs(a-b) for a,b in zip(rgb,color))<15)>2500
        wait_for(lambda:contains_target((130,54,183),"media-drawer"))
        _,height=grab(desk,"media-overview").size
        drag(desk,(291,height-149),(291,height-149))
        for key in "target":
            send(key)
        time.sleep(.6)
        wait_for(lambda:contains_target((31,185,78),"media-search"))
        drag(desk,(89,height-74),(89,height-74))
        def applied():
            text=json.loads(session.read_text())["shows"][0]["data"]
            layout=text["layouts"]["layout"]["slides"]
            assert not layout[0].get("background")
            key=layout[1].get("background")
            return key and text["media"][key]["path"]==str(target)
        wait_for(applied)
        send("Control_L+2")
        send("Control_L+o")
        out=wait_for(lambda:window("FreeShow • Output"))
        time.sleep(.7)
        # Changing an attachment never changes the held frame until the next take.
        assert max(grab(out,"media-held").getpixel((22,22)))<40
        send("End")
        def faithful(label):
            pixel=grab(out,label).getpixel((22,22))
            return max(abs(a-b) for a,b in zip(pixel,(31,185,78)))<=2
        wait_for(lambda:faithful("media-take"))
        send("Control_L+z")
        wait_for(lambda:not applied())
        assert faithful("media-undo-held")
        print("Verified 5000 file search, source mapping, held frame, take and undo",flush=True)
        close_window(desk)
        assert app.wait(timeout=10)==0
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
if __name__=="__main__":
    with tempfile.TemporaryDirectory() as td:
        exercise(Path(td),sys.argv[2])
