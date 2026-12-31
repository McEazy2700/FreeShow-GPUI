"""Open each document with the real executable and check what the audience sees."""
from visual import OUT, grab, wait_for, window, send
from pathlib import Path
import tempfile
import subprocess
import sys
import time
import json
import os
import zipfile

def examples():
    yield "Program.pdf", (Path(__file__).resolve().parents[1]/"tests/fixtures/Program.pdf").read_bytes(), ["OPENING","INTERVAL"]
    yield "Conference.pptx", (Path(__file__).resolve().parents[1]/"tests/fixtures/Conference.pptx").read_bytes(), ["PLENARY","BREAKOUT"]
    yield "Agenda.txt", "[Intro]\nREGISTRATION\n\n[Verse]\nThe doors open".encode("utf-16"), ["REGISTRATION"]
    yield "Order.opensong", b"""<song><title>Order</title><presentation>C V1 C</presentation>
    <lyrics>[V1]
 Second
[C]
 AFTERNOON
</lyrics></song>""", ["AFTERNOON","SECOND","AFTERNOON"]
    yield "Talk.openlyrics", b"""<song xmlns="http://openlyrics.info/namespace/2009/song">
      <properties><titles><title>Team meeting</title></titles></properties>
      <lyrics><verse name="v1"><lines>REPORTS<comment>PRIVATE</comment></lines>
      <lines>QUESTIONS</lines></verse></lyrics></song>""", ["REPORTS","QUESTIONS"]
    yield "Rehearsal.cho", b"{title: Rehearsal}\n{comment: PRIVATE}\nSOUND CHECK\n", ["SOUND"]
    from io import BytesIO
    from visual import item
    buffer = BytesIO()
    doc=dict(name="Packed", settings=dict(activeLayout="normal"),
             slides={k:dict(group="Verse",items=[item(k)],notes="PRIVATE") for k in ("FIRST","SECOND","THIRD")},
             layouts={"normal":{"name":"All","slides":[{"id":"FIRST"}]},
                      "event":{"name":"Event","slides":[{"id":"SECOND"},{"id":"THIRD"}]}})
    with zipfile.ZipFile(buffer,"w",zipfile.ZIP_DEFLATED) as f:
        f.writestr("data.json",json.dumps(dict(project=dict(name="Order",shows=[
            dict(type="section",name="Welcome",id="greeting"),
            dict(type="show",id="s",layout="event"),
            dict(type="show",id="s",layout="normal")]),shows=dict(s=doc))))
    yield "Service.project",buffer.getvalue(),["SECOND","THIRD"]

def exercise(binary,folder,example):
    name,contents,expected=example
    path=folder/name
    path.write_bytes(contents)
    prefix="import-"+path.stem
    env={**os.environ,"XDG_DATA_HOME":str(folder)}
    with (OUT/(prefix+".log")).open("wb") as log:
        proc=subprocess.Popen([binary,path],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=wait_for(lambda:window("FreeShow GPUI"))
            wait_for(lambda:(folder/"FreeShow-GPUI/session.json").exists())
            time.sleep(.6)
            send("Home")
            send("Control_L+o")
            audience=wait_for(lambda:window("FreeShow • Output"))
            time.sleep(.8)
            grab(desk,prefix+"-operator")
            for index,word in enumerate(expected):
                if index:
                    send("Right")
                    time.sleep(.7)
                case=prefix+"-"+str(index)
                def matches():
                    grab(audience,case)
                    text=subprocess.check_output(["tesseract",str(OUT/(case+".png")),"stdout","--psm","6"],text=True).upper()
                    if "PRIVATE" in text:
                        raise AssertionError(case+" leaked private notes")
                    return word in text
                wait_for(matches)
                print(case,word,flush=True)
            send("Alt_L+F4")
            if proc.wait(timeout=10)!=0:
                raise RuntimeError(prefix+" did not exit normally")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

if __name__=="__main__":
    for example in examples():
        with tempfile.TemporaryDirectory() as folder:
            exercise(Path(sys.argv[2]).resolve(),Path(folder),example)
