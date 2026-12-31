"""Check panel rendering and editable DrawingML preset import on Xvfb."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import time
import zipfile
from visual import OUT, ROOT, grab, send, wait_for, window
from startup import close_window

def fixtures(tmp):
    shapes=["polygon(50% 0%,61.8% 38.2%,100% 38.2%,69.1% 61.8%,80.9% 100%,50% 76.4%,19.1% 100%,30.9% 61.8%,0% 38.2%,38.2% 38.2%)",
            "ellipse(50% 50% at 50% 50%)",
            "polygon(0% 25%,60% 25%,60% 0%,100% 50%,60% 100%,60% 75%,0% 75%)"]
    colors=["#fac81a","#16da88","#2895ff"]
    def panel(i,style):
        return dict(type="text",style=f"left:{80+600*i}px;top:290px;width:500px;height:500px;"+style)
    items=[panel(i,f"background-color:{c};clip-path:{a};") for i,(a,c) in enumerate(zip(shapes,colors))]
    shaded=[panel(0,"background:linear-gradient(90deg,#ff0000 0%,#0000ff 100%);border-radius:60px;"),
            panel(1,"background:radial-gradient(circle,#ffffff 0%,#ff0000 100%);border-radius:250px;"),
            panel(2,"background:#4088ff;border:16px dashed #fff000;border-radius:60px 60px 0px 0px;")]
    slides=dict(plain=dict(group="Icons",items=items),gradient=dict(group="Fills",items=shaded))
    path=tmp/"Shapes.show"
    path.write_text(json.dumps(["sample",dict(name="Shapes",slides=slides,
      settings=dict(activeLayout="main"),layouts=dict(main=dict(name="Main",slides=[dict(id=k) for k in slides])))]))
    yield path,["vector","gradient"]
    path=tmp/"Presets.pptx"
    geom=""
    for i,kind in enumerate(["star5","ellipse","rightArrow"]):
        geom+=f"""<p:sp><p:nvSpPr><p:cNvPr id="{i+5}" name="{kind}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr><a:xfrm><a:off x="{(80+600*i)*6350}" y="1841500"/><a:ext cx="3175000" cy="3175000"/></a:xfrm>
        <a:prstGeom prst="{kind}"><a:avLst/></a:prstGeom>
        <a:solidFill><a:srgbClr val="{colors[i][1:].upper()}"/></a:solidFill></p:spPr></p:sp>"""
    with zipfile.ZipFile(ROOT/"tests/fixtures/Conference.pptx") as src,zipfile.ZipFile(path,"w") as dst:
        for key in src.namelist():
            data=src.read(key)
            if key=="ppt/slides/slide1.xml":
                text=data.decode()
                data=(text[:text.index("<p:pic>")]+geom+text[text.index("</p:spTree>"):]).encode()
            dst.writestr(key,data)
    yield path,["pptx-preset"]

def check(img,name):
    def at(x,y):
        return img.getpixel((round(img.width*x/1920),round(img.height*y/1080)))
    if name=="gradient":
        patch=img.crop(tuple(round(img.width*x/1920) for x in (775,390,1085,680)))
        # The gradient interpolates white to red. Any dark pixels in its
        # interior indicate seams where the black backdrop leaked through.
        return (patch.getextrema()[0][0]>245 and at(135,540)[0]>185 and at(530,540)[2]>180 and
                min(at(930,540))>190 and at(730,540)[1]<140 and
                at(1530,540)[2]>170)
    return (at(330,540)[0]>200 and at(930,540)[1]>160 and at(1530,540)[2]>200 and
            max(at(110,320))<65 and max(at(715,320))<65 and max(at(1310,320))<65)

def run(binary,tmp):
    for path,names in fixtures(tmp):
        root=tmp/path.stem
        root.mkdir()
        with (OUT/(path.stem+".log")).open("wb") as log:
            app=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(root)},stdout=log,stderr=subprocess.STDOUT)
            try:
                desk=wait_for(lambda:window("FreeShow GPUI"))
                wait_for(lambda:(root/"FreeShow-GPUI/session.json").exists())
                time.sleep(1.1)
                grab(desk,"operator-"+path.stem)
                send("Home")
                send("Control_L+o")
                audience=wait_for(lambda:window("FreeShow • Output"))
                time.sleep(.85)
                for n,name in enumerate(names):
                    if n:send("Right")
                    wait_for(lambda:check(grab(audience,name),name))
                    print("Verified",name,flush=True)
                close_window(desk)
                assert app.wait(timeout=15)==0
            finally:
                if app.poll() is None:
                    app.terminate()
                    app.wait(timeout=10)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(),Path(tmp))
