"""Check every built-in icon and a monochrome custom SVG on the audience display."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
from visual import OUT, ROOT, grab, send, wait_for, window
from startup import close_window

def run(binary,tmp):
    icons=json.loads((ROOT/"assets/pictograms.json").read_text())
    items=[]
    def icon(i,key,color,custom=None):
        style=f"left:{120*(i%16)+10}px;top:{20+130*(i//16)}px;width:100px;height:100px;color:{color};"
        items.append(dict(type="icon",id=key,style=style,customSvg=custom))
    for i,(name,color,_) in enumerate(icons):
        icon(i,name,color)
    icon(len(items),"external","#52ff75",'<svg viewBox="0 0 40 20"><rect width="40" height="20"/></svg>')
    path=tmp/"Symbols.show"
    path.write_text(json.dumps(["symbols",dict(name="Symbols",slides={"a":dict(group="Pictograms",items=items)},
             settings=dict(activeLayout="m"),layouts={"m":dict(name="All",slides=[dict(id="a")])})]))
    with (OUT/"symbols.log").open("wb") as log:
        app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(tmp)},stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI"))
            wait_for(lambda:(tmp/"FreeShow-GPUI/session.json").exists())
            time.sleep(1.1)
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(.9)
            def check():
                pic=grab(audience,"symbols")
                missing=[]
                for i in range(len(items)):
                    x=120*(i%16)
                    y=10+130*(i//16)
                    r=tuple(round(v*pic.width/1920) for v in (x,y,x+120,y+120))
                    tile=pic.crop(r)
                    if max(hi for _,hi in tile.getextrema())<50:
                        missing.append(items[i]["id"])
                if missing:
                    print("Missing",missing[:6],flush=True)
                    return False
                center=tile.getpixel((tile.width//2,tile.height//2))
                return center[1]>220 and center[0]<120 and max(tile.getpixel((tile.width//2,6)))<40
            wait_for(check)
            print("Verified",len(icons),"bundled icons and 1 custom SVG",flush=True)
            close_window(desk)
            assert app.wait(timeout=15)==0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(),Path(tmp))
