"""Native X11 regression run. Use an isolated Xvfb desktop, never a user's display.
Requires Linux, XTest, xwininfo, ImageMagick, Tesseract and Pillow.
"""
import ctypes as c
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from PIL import Image

os.environ["OMP_THREAD_LIMIT"]="1"
ROOT = Path(__file__).resolve().parents[1]
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(exist_ok=True, parents=True)
if os.environ.get("FREESHOW_TEST_DISPLAY") != os.environ["DISPLAY"]:
    raise SystemExit("Set FREESHOW_TEST_DISPLAY to the isolated test DISPLAY")
x = c.CDLL("libX11.so.6")
xt = c.CDLL("libXtst.so.6")
x.XOpenDisplay.restype = c.c_void_p
display = c.c_void_p(x.XOpenDisplay(None))
assert display

def send(keys):
    codes = [x.XKeysymToKeycode(display, x.XStringToKeysym(k.encode())) for k in keys.split("+")]
    for down in [1,0]:
        for code in (codes if down else reversed(codes)):
            xt.XTestFakeKeyEvent(display,code,down,0)
    x.XFlush(display)
    time.sleep(.18)

def window(name):
    tree = subprocess.check_output(["xwininfo","-root","-tree"],text=True)
    matches = re.findall(r'(0x[0-9a-f]+) "'+re.escape(name)+'"',tree)
    return matches[0] if matches else None

def wait_for(test):
    start = time.monotonic()
    while not (result:=test()):
        if time.monotonic()-start > 24:
            raise RuntimeError("Display timeout. Inspect " + str(OUT / 'process.log'))
        time.sleep(.2)
    return result

def grab(win,case):
    path = OUT / (case+".png")
    subprocess.run(["import","-window",win,str(path)],check=True)
    return Image.open(path).convert("RGB")

def after_change(win,case,last,region=None):
    # A compositor can present several frames late on an overloaded machine.
    # Never score a stale frame or a changing stage clock as a slide change.
    def fingerprint(image):
        return (image.crop(region) if region else image).tobytes()
    def capture():
        shot=grab(win,case)
        return shot if last is None or fingerprint(shot)!=fingerprint(last) else None
    return wait_for(capture)

def item(text, color="#ffffff", size=94, box=(64,70,1792,940), align="center"):
    style = f"font-size:{size}px;font-weight:bold;color:{color};"
    rect = ";".join(f"{k}:{n}px" for k,n in zip(["left","top","width","height"],box))
    return dict(style=rect, align=f"align-items:center;text-align:{align};",
                lines=[dict(text=[dict(value=t,style=style)],align="") for t in text.split("\n")])

def fixture():
    rich = item("ALPHA  ", "#ff4455", 110)
    rich["lines"][0]["text"].append(dict(value="BETA",style="color:#22ff44;font-style:italic;font-size:110px;"))
    return {
        "intro":[item("CONFERENCE\nWelcome")],
        "mixed":[rich],
        "lower":[item("JORDAN LEE","#ffcc42",90,(90,700,1700,156),"left"),
                 item("Guest speaker","#ffffff",60,(90,855,1700,105),"left")],
        "reading":[item("A long reading should wrap across the screen without dropping the end of a sentence. "
                "Every seat in the room needs a clear view of the final line. Check the last word. FINISH")],
        "wide":[item("WWWWWWWWWWWWWWWWWWWW",size=181)],
        "multilingual":[item("Olá, São Paulo\nΚαλημέρα κόσμε\nМир всем")],
        "image":[item("NIGHT SKY")],
        "video":[item("MOTION")],
        "blank":[],
        "art":[dict(src=str(ROOT/"assets/night.jpg"),type="media",style="left:70px;top:95px;width:790px;height:880px;"),
               item("PANEL TWO",box=(900,80,955,930))],
        "widgets":[dict(type="qr_code",qr_code={"text":"FreeShow native rehearsal"},style="left:130px;top:140px;width:800px;height:800px;"),
                   dict(type="clock",clock={"type":"custom","customFormat":"[CLOCK] HH:mm"},style="left:950px;top:350px;width:900px;height:300px;color:#ffffff;font-size:95px;")],
        "panel":[dict(type="text",style="left:120px;top:650px;width:1680px;height:300px;background-color:#2455a7;border:12px solid #43f9ac;border-radius:40px;box-shadow:4px 12px 20px #000a;"),
                 item("SPEAKER",size=110,box=(155,700,1610,200))],
        "dynamic":[item("{show_name}\nPAGE {slide_number} OF {layout_slides}\n{meta_speaker?PENDING}",size=104)],
        "reveal":[item("OUTLINE",box=(30,100,1860,220)),
                  dict(item("MORNING\nEVENING",box=(30,350,1860,620)),lineReveal=True)],
        "lines":[item("FIRST\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight\nNine\nLAST",size=154)],
    }

def run(binary,private):
    tests=fixture()
    order=[]
    slides={}
    for name,items in tests.items():
        slides[name]=dict(group=name,items=items,notes="PRIVATE NOTE",settings={"color":"#101827"})
        entry={"id":name,"transition":{"type":"none"},"mediaTransition":{"type":"none"}}
        if name in ["image","video"]:
            entry["background"]=name
        if name=="blank":
            entry["actions"]={"clearBackground":True}
        order.append(entry)
    data=dict(name="Visual checks",settings={"activeLayout":"layout"},slides=slides,
        layouts={"layout":{"name":"Tests","slides":order}},
        media={"image":{"path":str(ROOT/"assets/night.jpg")},"video":{"path":str(ROOT/"tests/fixtures/motion.mp4")}})
    path=private/"visual.show"
    path.write_text(json.dumps(["visual",data]),encoding="utf-8")
    process=subprocess.Popen([binary,path],env={**os.environ,"XDG_DATA_HOME":str(private)},
        stdout=(OUT/"process.log").open("wb"),stderr=subprocess.STDOUT)
    failures=[]
    def check(test,why):
        if not test: failures.append(why)
    try:
        desk=wait_for(lambda:window("FreeShow GPUI"))
        wait_for(lambda:(private/"FreeShow-GPUI/session.json").exists())
        time.sleep(1)
        send("Home")
        send("Control_L+o")
        audience=wait_for(lambda:window("FreeShow • Output"))
        send("Control_L+Shift_L+o")
        stage=wait_for(lambda:window("FreeShow • Stage"))
        time.sleep(1)
        grab(desk,"operator")
        intro=grab(audience,"before-lock")
        send("l")
        send("Right")
        time.sleep(.55)
        check(intro.tobytes()==grab(audience,"locked").tobytes(),"Lock let navigation through")
        send("l")
        send("b")
        time.sleep(.5)
        check(max(v for _,v in grab(audience,"text-hidden").getextrema())<70,"Text still visible after B")
        send("b")
        time.sleep(.5)
        previous=None
        previous_stage=None
        for i,name in enumerate(tests):
            if i:send("Right")
            time.sleep(1.45 if name=="video" else .55)
            img=after_change(audience,name,previous)
            # In the first quarter of the stage header only the group name changes.
            previous_stage=after_change(stage,"stage-"+name,previous_stage,(0,0,215,49))
            if name=="blank":
                def cleared():
                    shot=grab(audience,name)
                    return shot if max(v for _,v in shot.getextrema())<60 else None
                img=wait_for(cleared)
            previous=img
            pixels=list(img.get_flattened_data() if hasattr(img,"get_flattened_data") else img.getdata())
            red=sum(r>180 and g<120 for r,g,b in pixels)
            green=sum(g>180 and r<120 for r,g,b in pixels)
            white=sum(min(p)>200 for p in pixels)
            if name=="mixed":
                check(red>100 and green>100,"Missing styled text runs")
            elif name=="blank":
                check(max(map(max,pixels))<60,"Clear background left output visible")
            elif name=="video":
                time.sleep(.4)
                other=grab(audience,"video-2")
                check(img.tobytes()!=other.tobytes() and red>1000,"Motion background is static or missing")
            else:
                check(white>70,name+" has no readable text")
            if name in ("art","image"):
                check(len(set(pixels))>1200,name+" missing media")
            if name=="widgets":
                import shutil
                if shutil.which("zbarimg"):
                    qr=subprocess.check_output(["zbarimg","--quiet","--raw",str(OUT/"widgets.png")],text=True).strip()
                else:
                    import zxingcpp
                    code=zxingcpp.read_barcode(img)
                    qr=code.text if code else ""
                check(qr=="FreeShow native rehearsal","QR could not be scanned")
            if name=="panel":
                blue=sum(abs(r-36)<6 and abs(g-85)<6 and abs(b-167)<6 for r,g,b in pixels)
                edge=sum(g>220 and 35<r<110 and 130<b<205 for r,g,b in pixels)
                check(blue>img.width*img.height*.14 and edge>img.width,"Panel fill or border missing")
                check(max(abs(a-b) for a,b in zip(img.getpixel((img.width//2,img.height//4)),(16,24,39)))<=2,"Panel escaped its bounds")
            if name=="reveal":
                for key,step in [("Right","first"),("Right","both"),("Left","back"),("Right","again")]:
                    send(key)
                    time.sleep(.35)
                    prev=after_change(audience,"reveal-"+step,previous)
                    previous=prev
                check(grab(audience,"reveal-final").tobytes()==previous.tobytes(),"Unstable line reveal")
            if name=="reading":
                rows=sum(any(min(img.getpixel((u,v)))>155 for u in range(0,img.width,2)) for v in range(img.height))
                check(rows>55,"Reading shrank to an illegible single line")
            if name=="wide":
                bright=[i%img.width for i,p in enumerate(pixels) if min(p)>180]
                check(bool(bright) and min(bright)>28 and max(bright)<img.width-28, "Wide glyphs hit the text-box edge")
        send("Control_L+f")
        for key in "checks":
            send(key)
        time.sleep(.55)
        grab(desk,"search")
        send("Return")
        time.sleep(.55)
        check(grab(audience,"search-held").tobytes()==previous.tobytes(),"Searching took the selection live")
        send("Return")
        wait_for(lambda:grab(audience,"search-taken").tobytes()==intro.tobytes())
        send("F1")
        time.sleep(.5)
        check(max(b for a,b in grab(audience,"clear").getextrema())==0,"F1 did not clear audience")
        send("Alt_L+F4")
        check(process.wait(timeout=10)==0,"Closing presenter failed")
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=8)
    expected_pages={
        "panel":["SPEAKER"],"dynamic":["VISUAL","CHECKS","PAGE","PENDING"],
        "reveal":["OUTLINE"],"reveal-first":["OUTLINE","MORNING"],
        "reveal-both":["MORNING","EVENING"],"reveal-back":["MORNING"],
        "reveal-again":["MORNING","EVENING"],
        "intro":["CONFERENCE","WELCOME"],"reading":["FINISH"],"lines":["FIRST","LAST"],"lower":["JORDAN","SPEAKER"],"mixed":["ALPHA","BETA"]}
    for name,expected in expected_pages.items():
        if name=="panel":
            # Tesseract treats the outlined lower third as a graphic. Read the
            # interior separately while checking its geometry in the pixel test.
            img=Image.open(OUT/"panel.png")
            img.crop((img.width//4,int(.635*img.height),3*img.width//4,int(.862*img.height))).convert("L").point(lambda p: 0 if p>=190 else 255).save(OUT/"panel-label.png")
            result=subprocess.run(["tesseract",str(OUT/"panel-label.png"),"stdout","--psm","7"],capture_output=True,text=True,check=True)
        else:
            result=subprocess.run(["tesseract",str(OUT/(name+".png")),"stdout","--psm","6"],capture_output=True,text=True,check=True)
        text=result.stdout.upper()
        check(all(v in text for v in expected),name+" missing OCR content: "+repr(text))
        check("PRIVATE" not in text,"Notes on audience screen")
        if name=="dynamic":
            check(str(list(tests).index(name)+1) in text and str(len(tests)) in text, "Wrong page values: "+text)
        if name in ("reveal","reveal-first","reveal-back"):
            check("EVENING" not in text and (name!="reveal" or "MORNING" not in text), "Unexpected revealed line: "+text)
    for name in ("intro","reading","lines","lower"):
        result=subprocess.run(["tesseract",str(OUT/("stage-"+name+".png")),"stdout","--psm","6"],capture_output=True,text=True,check=True)
        text=result.stdout.upper()
        check("PRIVATE" in text, name+" stage notes missing: "+repr(text))
        if name=="intro": check("ALPHA" in text, "Missing next cue on stage")
        if name=="reading":
            # The next-slide preview is excluded so it cannot hide a stale reading.
            from io import BytesIO
            buf=BytesIO()
            Image.open(OUT/"stage-reading.png").crop((0,50,800,297)).save(buf,format="PNG")
            current=subprocess.run(["tesseract","stdin","stdout","--psm","6"],input=buf.getvalue(),capture_output=True,check=True).stdout.decode().upper()
            check("FINISH" in current and "LONG" in current,"Reading missing from stage current area: "+current)
    from io import BytesIO
    buf=BytesIO()
    clock=Image.open(OUT/"widgets.png")
    clock.crop((clock.width//2,clock.height//4,clock.width,3*clock.height//4)).save(buf,format="PNG")
    label=subprocess.run(["tesseract","stdin","stdout","--psm","7"],input=buf.getvalue(),capture_output=True,check=True).stdout.decode().upper()
    check("CLOCK" in label and any(ch.isdigit() for ch in label),"Custom clock text missing: "+label)
    (OUT/"results.json").write_text(json.dumps({"cases":list(tests),"failures":failures},indent=2))
    print(json.dumps(failures))
    return len(failures)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as directory:
        sys.exit(run(Path(sys.argv[2]).resolve(),Path(directory)))
