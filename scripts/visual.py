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
    # Closing a GPUI window can destroy a drawable between XQueryTree
    # and XGetGeometry. Retry only that race, never infer a closed output
    # from a failed query or ignore an unavailable X server.
    for attempt in range(5):
        result = subprocess.run(["xwininfo","-root","-tree"], capture_output=True, text=True)
        if result.returncode == 0:
            tree = result.stdout
            break
        if attempt == 4 or not any(s in result.stderr for s in ("Bad Window", "Bad Drawable")):
            result.check_returncode()
        time.sleep(.05)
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
    typography=item("LARGE ", "#ff425a", 165)
    typography["lines"][0]["text"].append(dict(value="Small",style="font-size:74px;color:#54fc70;font-weight:bold;"))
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
        "typography":[typography],
        "schedule":[dict(type="table",style="left:160px;top:240px;width:1600px;height:600px;font-size:90px;color:#ffffff;",
                         table=dict(headers=True,borderColor="#569acc",borderWidth=5,rows=[
                             dict(cells=[dict(text="TOPIC"),dict(text="ROOM")]),
                             dict(cells=[dict(text="ART"),dict(text="WEST")])]))],
        "deferred":[item("START",box=(70,120,1780,300)),
                    dict(item("FINALE",box=(70,610,1780,280)),actions=dict(showTimer=3,transition={"type":"none"}))],
        "effects":[dict(item("ROTATE",size=145,box=(80,100,850,880)),
                        actions={"transition":{"in":{"type":"spin","duration":4000,"easing":"linear"}}}),
                   dict(item("FOCUS",size=145,box=(990,100,850,880)),
                        actions={"transition":{"in":{"type":"blur","duration":4000,"easing":"linear"}}})],
        "ticker":[item("ANNOUNCEMENTS",size=110,box=(90,110,1740,450)),
                  dict(item("TICKER",size=100,box=(170,620,1580,270)),
                       scrolling={"type":"right_left","speed":12,"gap":240})],
        "lines":[item("FIRST\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight\nNine\nLAST",size=154)],
    }

def check_table(path,expected,check):
    from io import BytesIO
    img=Image.open(path).convert("L")
    for index,word in enumerate(expected):
        # Check the words by row and column so a transposed table fails.
        left=160+800*(index%2)
        top=240+300*(index//2)
        bounds=((left+30)*img.width//1920,(top+30)*img.height//1080,
                (left+770)*img.width//1920,(top+270)*img.height//1080)
        data=BytesIO()
        img.crop(bounds).point(lambda p:0 if p>175 else 255).save(data,format="PNG")
        result=subprocess.run(["tesseract","stdin","stdout","--psm","7"],input=data.getvalue(),capture_output=True,check=True)
        text=result.stdout.decode().strip().upper()
        check(word==text,f"Cell {index+1} expected {word}, saw {text}")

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
        time.sleep(.8)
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
            take_time=time.monotonic()
            time.sleep(.55)
            img=after_change(audience,name,previous)
            # In the first quarter of the stage header only the group name changes.
            previous_stage=after_change(stage,"stage-"+name,previous_stage,(0,0,215,49))
            if name=="video":
                # A text-only frame can arrive before the decoder. Require
                # two distinct frames of the actual color-bar fixture.
                def decoded(label, first=None):
                    frame=grab(audience,label)
                    pix=frame.resize((96,54))
                    colors=pix.get_flattened_data() if hasattr(pix,"get_flattened_data") else pix.getdata()
                    if sum(r>180 and g<120 and b<120 for r,g,b in colors)<100:
                        return None
                    if first is not None and frame.tobytes()==first.tobytes():
                        return None
                    return frame
                img=wait_for(lambda:decoded("video"))
                print(f"First verified color bars after {time.monotonic()-take_time:.2f} s including stage capture")
            if name=="blank":
                def cleared():
                    shot=grab(audience,name)
                    return shot if max(v for _,v in shot.getextrema())<60 else None
                img=wait_for(cleared)
            if name=="lines":
                # The previous ticker changes on every frame. A different
                # screenshot alone cannot tell us the next take is visible.
                def reached_last():
                    shot=grab(audience,name)
                    words=subprocess.check_output(["tesseract",str(OUT/"lines.png"),"stdout","--psm","6"],
                        stderr=subprocess.DEVNULL,text=True).upper()
                    return shot if "FIRST" in words and "LAST" in words else None
                img=wait_for(reached_last)
            if name=="effects":
                # Sample motion separately. Only the settled text should be white.
                moving=after_change(audience,"effects-moving",img)
                time.sleep(4.15)
                img=grab(audience,"effects-final")
                for i,kind in enumerate(("spin","blur")):
                    area=(i*img.width//2,0,(i+1)*img.width//2,img.height)
                    check(moving.crop(area).tobytes()!=img.crop(area).tobytes(),kind+" did not animate")
            previous=img
            pixels=list(img.get_flattened_data() if hasattr(img,"get_flattened_data") else img.getdata())
            red=sum(r>180 and g<120 for r,g,b in pixels)
            green=sum(g>180 and r<120 for r,g,b in pixels)
            white=sum(min(p)>200 for p in pixels)
            if name=="mixed":
                check(red>100 and green>100,"Missing styled text runs")
            elif name=="typography":
                def rows_of(predicate):
                    return {i//img.width for i,(r,g,b) in enumerate(pixels) if predicate(r,g,b)}
                larger=rows_of(lambda r,g,b:r>200 and g<100)
                smaller=rows_of(lambda r,g,b:g>210 and r<135)
                check(smaller and len(larger)>1.6*len(smaller) and abs(max(larger)-max(smaller))<5,
                      "Expected two font sizes sharing a baseline")
            elif name=="blank":
                check(max(map(max,pixels))<60,"Clear background left output visible")
            elif name=="video":
                time.sleep(.4)
                other=wait_for(lambda:decoded("video-2",img))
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
            if name=="deferred":
                # Compare only this text box, which starts hidden at take time.
                area=(0,int(img.height*.55),img.width,img.height)
                check(max(img.crop(area).getextrema()[0])<80,"Deferred text appeared too early")
                previous=after_change(audience,"deferred-ready",img,area)
            if name=="ticker":
                area=(0,int(img.height*.55),img.width,img.height)
                moving=after_change(audience,"ticker-moving",img,area)
                fixed=(0,0,img.width,int(img.height*.5))
                check(moving.crop(fixed).tobytes()==img.crop(fixed).tobytes(),"Ticker moved stationary heading")
                previous=moving
            if name=="reading":
                rows=sum(any(min(img.getpixel((u,v)))>155 for u in range(0,img.width,2)) for v in range(img.height))
                check(rows>55,"Reading shrank to an illegible single line")
            if name=="wide":
                bright=[i%img.width for i,p in enumerate(pixels) if min(p)>180]
                check(bool(bright) and min(bright)>28 and max(bright)<img.width-28, "Wide glyphs hit the text-box edge")
        def drawer_open(shot):
            r,g,b=shot.getpixel((int(shot.width*.68),shot.height-150))
            return abs(r-47)+abs(g-53)+abs(b-66)<6
        def found():
            shot=grab(desk,"search")
            if not drawer_open(shot):
                return False
            def result_at(offset):
                return any(r>190 and g<50 and 80<b<180
                           for x in range(34) for y in range(30)
                           for r,g,b in [shot.getpixel((x,shot.height-130+offset+y))])
            return result_at(0) and not result_at(30)
        send("Control_L+f")
        wait_for(lambda:drawer_open(grab(desk,"search-open")))
        for key in "checks":
            send(key)
        wait_for(found)
        send("Return")
        wait_for(lambda:not drawer_open(grab(desk,"search-selected")))
        check(grab(audience,"search-held").tobytes()==previous.tobytes(),"Searching took the selection live")
        send("Return")
        wait_for(lambda:grab(audience,"search-taken").tobytes()==intro.tobytes())
        start=time.monotonic()
        send("period")
        while max(b for a,b in grab(audience,"clear").getextrema())!=0:
            if time.monotonic()-start>3:
                raise AssertionError("Period did not clear audience within three seconds")
            time.sleep(.05)
        clear_ms=round(1000*(time.monotonic()-start))
        print(f"Observed black frame after {clear_ms} ms including key injection and capture")
        send("Alt_L+F4")
        check(process.wait(timeout=10)==0,"Closing presenter failed")
    finally:
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=8)
    expected_pages={
        "schedule":["TOPIC","ROOM","ART","WEST"],"deferred":["START"],"deferred-ready":["START","FINALE"],
        "effects-final":["ROTATE","FOCUS"],"ticker":["ANNOUNCEMENTS"],
        "panel":["SPEAKER"],"dynamic":["VISUAL","CHECKS","PAGE","PENDING"],
        "reveal":["OUTLINE"],"reveal-first":["OUTLINE","MORNING"],
        "reveal-both":["MORNING","EVENING"],"reveal-back":["MORNING"],
        "reveal-again":["MORNING","EVENING"],
        "intro":["CONFERENCE","WELCOME"],"reading":["FINISH"],"lines":["FIRST","LAST"],"lower":["JORDAN","SPEAKER"],"mixed":["ALPHA","BETA"]}
    for name,expected in expected_pages.items():
        if name=="schedule":
            check_table(OUT/"schedule.png",expected,check)
            continue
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
    (OUT/"results.json").write_text(json.dumps({"cases":list(tests),"failures":failures,"observed_clear_ms":clear_ms},indent=2))
    print(json.dumps(failures))
    return len(failures)

if __name__=="__main__":
    with tempfile.TemporaryDirectory() as directory:
        sys.exit(run(Path(sys.argv[2]).resolve(),Path(directory)))
