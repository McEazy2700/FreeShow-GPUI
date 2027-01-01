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

def pro_examples():
    """Synthetic native RVPresentationDocument and binary Presentation files."""
    import base64
    import struct

    def rich(label):
        return (r"{\rtf1\ansi\qc\b\fs192 " + label + r"\par}").encode("ascii")

    def legacy(label, enabled="true"):
        body = base64.b64encode(rich(label)).decode("ascii")
        return f"""<RVDisplaySlide enabled="{enabled}" notes="PRIVATE">
        <array rvXMLIvarName="displayElements"><RVTextElement>
          <RVRect3D rvXMLIvarName="position">20 100 0 1240 520 0</RVRect3D>
          <NSString rvXMLIvarName="RTFData">{body}</NSString>
        </RVTextElement></array></RVDisplaySlide>"""

    xml = f"""<RVPresentationDocument name="Workshop" docTypeSize="1280 720">
      <array rvXMLIvarName="groups">
        <RVSlideGrouping uuid="a" name="Workshop" color="0.4 0.6 1 1">
          <array rvXMLIvarName="slides">
          {legacy("WORKSHOP")}{legacy("PRIVATE", "false")}{legacy("DISCUSSION")}
          </array>
        </RVSlideGrouping>
      </array>
    </RVPresentationDocument>"""
    yield "Workshop.pro6", xml.encode(), ["WORKSHOP", "DISCUSSION"]

    def varint(number):
        data = bytearray()
        while number >= 128:
            data.append((number & 127) | 128)
            number >>= 7
        data.append(number)
        return bytes(data)

    def field(n, data):
        return varint(n * 8 + 2) + varint(len(data)) + data

    def uid(n, value):
        return field(n, field(1, value))

    def pair(n, a, b):
        return field(n, struct.pack("<BdBd", 9, a, 17, b))

    def group(key, label):
        return field(12, field(1, uid(1, key) + field(2, label.encode())) + uid(2, key))

    def cue(key, label):
        rect = field(3, pair(1, 0, 90) + pair(2, 1280, 540))
        text = field(13, field(5, rich(label)) + bytes([6 * 8, 1]))
        graphic = field(1, field(1, rect + text))
        slide = field(1, graphic + pair(6, 1280, 720)) + field(2, field(1, rich("PRIVATE")))
        action = field(10, field(23, field(2, slide)))
        return field(13, uid(1, key) + action + bytes([12 * 8, 1]))

    order = uid(3, b"a") + uid(3, b"b") + uid(3, b"a")
    arrangement = field(11, uid(1, b"live") + field(2, b"Live") + order)
    binary = (uid(2, b"meeting") + field(3, b"Meeting") + uid(10, b"live") + arrangement
              + group(b"b", "Final") + group(b"a", "First")
              + cue(b"b", "CLOSING") + cue(b"a", "SCHEDULE"))
    yield "Meeting.pro", binary, ["SCHEDULE", "CLOSING", "SCHEDULE"]


def portable_examples():
    from io import BytesIO
    easy="""<EasiSlides><Item><Title1>Campus guide</Title1><Contents>[1]LIBRARY[2]COURTYARD</Contents></Item></EasiSlides>"""
    yield "EasySlides.xml",easy.encode("utf-16"),["LIBRARY","COURTYARD"]
    yield "VerseView.xml",b"""<songDB><song><name>Information</name>
        <slide><![CDATA[<slide>RECEPTION<slide>CAFETERIA<slide>]]></slide>
        </song></songDB>""",["RECEPTION","CAFETERIA"]
    yield "MediaShout.ssc",b"""<MediaShout5_Document><Cues><Song>
        <StageHeader><Text>PRIVATE</Text></StageHeader><Content>
        <Element><Text>LOBBY</Text></Element><Element><Text>THEATRE</Text></Element>
        </Content></Song></Cues></MediaShout5_Document>""",["LOBBY","THEATRE"]
    archive=BytesIO()
    with zipfile.ZipFile(archive,"w",zipfile.ZIP_DEFLATED) as z:
        z.writestr("document.xml", """<song><title>Briefing</title><notes>PRIVATE</notes>
        <lyrics><section title="Entry"><lyrics>VISITORS</lyrics></section>
        <section title="Ground"><lyrics>ASSEMBLY</lyrics></section></lyrics>
        <translation><name>fr</name><tlyrics>ACCUEIL

SALLE</tlyrics></translation></song>""")
    yield "Quelea.qsp",archive.getvalue(),["VISITORS","ASSEMBLY"]

def examples():
    yield from portable_examples()
    yield from pro_examples()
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
            # The native window and autosave may exist while GPUI is creating
            # its first swapchain. Wait until the operator is actually painted.
            def painted():
                shot=grab(desk,prefix+"-opening")
                return any(r>180 and g<98 and b>60 for r,g,b in shot.crop((0,0,220,100)).getdata())
            wait_for(painted)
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
            assert path.read_bytes()==contents, prefix+" changed the source file"
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)

if __name__=="__main__":
    for example in examples():
        with tempfile.TemporaryDirectory() as folder:
            exercise(Path(sys.argv[2]).resolve(),Path(folder),example)
