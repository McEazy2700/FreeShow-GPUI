"""Pair two real GPUI apps on loopback under disposable Xvfb and xfwm4 only.

Use /usr/bin/python3 src/stage/paired.py OUTPUT_DIR target/debug/freeshow-gpui.
Requires desktop-test.sh dependencies, GTK3 and an isolated X clipboard.
"""
from contextlib import ExitStack, contextmanager
import ctypes as c
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, x, xt
from poll import words


def windows(title):
    try:
        tree = subprocess.check_output(["xwininfo","-root","-tree"],text=True)
    except subprocess.CalledProcessError:
        return set()
    return set(re.findall(r'(0x[0-9a-f]+) "'+re.escape(title)+'"',tree))


def front(win):
    # xfwm reparents client windows, so ask the WM to raise the operator.
    class Message(c.Structure):
        _fields_ = [("type",c.c_int),("serial",c.c_ulong),("send",c.c_int),
                    ("display",c.c_void_p),("window",c.c_ulong),("atom",c.c_ulong),
                    ("format",c.c_int),("data",c.c_long*5)]
    class Event(c.Union):
        _fields_ = [("msg",Message),("pad",c.c_long*24)]
    ev=Event()
    m=ev.msg
    m.type=33
    m.display=display
    m.window=int(win,16)
    m.atom=x.XInternAtom(display,b"_NET_ACTIVE_WINDOW",0)
    m.format=32
    m.data[0]=2
    x.XSendEvent(display,x.XDefaultRootWindow(display),0,(1<<20)|(1<<19),c.byref(ev))
    x.XFlush(display)
    time.sleep(.45)
    x.XSetInputFocus(display,int(win,16),2,0)
    x.XFlush(display)
    time.sleep(.3)


def keyboard(text):
    for ch in text:
        send("period" if ch=="." else ch)


def clipboard_check(mode):
    # No clipboard data on stdout, the command line, or in any assertion.
    result=subprocess.run([sys.executable,"-c", """
import gi, re, sys
gi.require_version("Gtk","3.0")
from gi.repository import Gtk,Gdk
text=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).wait_for_text() or ""
ok=text=="127.0.0.1" if sys.argv[1]=="ip" else re.fullmatch(r"FS-STAGE1-127[.]0[.]0[.]1:[0-9]+/[0-9a-f]{64}",text)
sys.exit(0 if ok else 1)
""", mode],timeout=8)
    assert result.returncode==0,"Expected only the synthetic loopback address or invitation"


def button(win,label,case,peer=False,stop=False):
    color=(132,43,70) if stop else (35,97,90) if peer else (52,54,74)
    xt.XTestFakeMotionEvent(display,0,525,123,0)
    x.XFlush(display)
    cache={}
    def locate():
        pic=grab(win,"paired-"+case)
        pixels=pic.load()
        for y in range(149,420):
            left=None
            for pos in range(231,pic.width-240):
                if pixels[pos,y]==color:
                    if left is None:
                        left=pos
                elif left is not None:
                    if pos-left>40 and pixels[left+5,y-1]!=color and pixels[left+5,y+26]==color:
                        rect=(left,y,pos,y+28)
                        if rect not in cache:
                            cache[rect]=words(pic.crop(rect).resize(((pos-left)*3,84)))
                        if cache[rect]==label:
                            print("Found",case,flush=True)
                            return ((left+pos)//2,y+14)
                    left=None
    try:
        return wait_for(locate)
    except RuntimeError as exc:
        raise AssertionError(f"Missing {case} {cache}") from exc


@contextmanager
def operator(root,binary,role,layout=None):
    folder=root/role
    profile=folder/"FreeShow-GPUI"
    profile.mkdir(parents=True)
    path=folder/"service.fsproject"
    fixture(path)
    chat=dict(kind="Chat",rect=[100,80,1720,920],size=132,bold=True,fg=0xffdc88,
              align="center",visible=True,label="")
    if layout is None:
        layout=dict(name="Presenter",items=[chat],background=0x161624)
    (profile/"stages.json").write_text(json.dumps(dict(active=0,layouts=[layout])))
    env=dict(os.environ,XDG_DATA_HOME=str(folder),XDG_CONFIG_HOME=str(folder/"config"),
             FREESHOW_FRAME_PROBE="1",LP_NUM_THREADS="2")
    desk_title="FreeShow GPUI - Frame ready"
    stage_title="FreeShow • Stage"
    desks=windows(desk_title)
    stages=windows(stage_title)
    with (OUT/f"paired-{role}.log").open("wb") as log:
        proc=subprocess.Popen([binary,path],env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            desk=next(iter(wait_for(lambda:windows(desk_title)-desks)))
            wait_for(lambda:(profile/"session.json").exists())
            time.sleep(1)
            front(desk)
            send("Home")
            send("3")
            time.sleep(.7)
            send("Control_L+Shift_L+o")
            stage=next(iter(wait_for(lambda:windows(stage_title)-stages)))
            time.sleep(.7)
            front(desk)
            yield desk,stage
            close_window(desk)
            assert proc.wait(timeout=16)==0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
    for file in profile.rglob("*.json"):
        body=file.read_text()
        for text in ["FS-STAGE1-","solo","confirmcue","readycue"]:
            assert text not in body, file.name


def board(win,case,expected):
    last=""
    def check():
        nonlocal last
        pic=grab(win,"paired-"+case)
        if pic.getpixel((15,15))!=(22,22,36):
            return None
        pixels=sum(n for n,rgb in pic.getcolors(2**20) if rgb==(255,220,136))
        if not expected:
            return pixels==0
        if pixels<200:
            return None
        out=subprocess.check_output(["tesseract",str(OUT/f"paired-{case}.png"),"stdout","--psm","6"],text=True)
        last="".join(ch for ch in out.lower() if ch.isalpha())
        return all(word in last for word in expected) and ("solo" in last)==("solo" in expected)
    try:
        wait_for(check)
    except RuntimeError as exc:
        raise AssertionError(f"{case} expected {expected}, saw {last}") from exc
    print("Verified",case,flush=True)


def badge(win, case):
    """Confirm the link stays visible on Show and return the Stop target."""
    def locate():
        pic = grab(win, "paired-" + case)
        # The content window can be inset by 12 pixels on all sides.
        y = 20 + pic.height - 760
        top = [pic.getpixel((i, y)) for i in range(120, 460)]
        if top.count((35, 97, 90)) < 48:
            return None
        red = [120 + i for i, rgb in enumerate(top) if rgb == (132, 43, 70)]
        if len(red) < 28:
            return None
        # Do not pass with the Stage page's green send control still visible.
        body = pic.crop((245, 150, pic.width - 244, 325))
        if any(rgb == (35, 97, 90) and n > 500 for n, rgb in body.getcolors(2**20)):
            return None
        return (red[0] + red[-1]) // 2, y
    return wait_for(locate)


def exercise(root,binary):
    with ExitStack() as stack:
        host,primary=stack.enter_context(operator(root,binary,"host"))
        send("Control_L+o")
        audience=next(iter(wait_for(lambda:windows("FreeShow • Output"))))
        time.sleep(1)
        original=grab(audience,"paired-audience")
        front(host)
        click(host,button(host,"stagelink","host-off"))
        start=button(host,"hostonlan","host-setup")
        click(host,(start[0]+130,start[1]))
        keyboard("127.0.0.1")
        send("Control_L+a")
        send("Control_L+c")
        clipboard_check("ip")
        click(host,start)
        copy=button(host,"copyinvitation","host-listening")
        click(host,copy)
        clipboard_check("invite")
        peer,secondary=stack.enter_context(operator(root,binary,"guest"))
        click(peer,button(peer,"stagelink","guest-off"))
        check=button(peer,"checkinvitation","guest-setup")
        click(peer,(check[0]-190,check[1]))
        send("Control_L+v")
        time.sleep(.55)
        click(peer,check)
        click(peer,button(peer,"connect","guest-reviewed"))
        button(peer,"sendtopeer","guest-ready",True)
        front(host)
        send_to_peer=button(host,"sendtopeer","host-ready",True)
        offset=grab(host,"paired-host").height-760
        click(host,(405,140+offset))
        keyboard("solo")
        click(host,(869,140+offset))
        board(primary,"local",["solo"])
        board(secondary,"peer-empty",[])
        click(host,(send_to_peer[0]-195,send_to_peer[1]))
        keyboard("readycue")
        click(host,send_to_peer)
        board(secondary,"peer-received",["readycue"])
        click(host, (445, 53 + offset))  # Return to Show while still linked.
        badge(host, "on-show")
        front(peer)
        respond=button(peer,"sendtopeer","peer-ready",True)
        click(peer,(respond[0]-195,respond[1]))
        keyboard("confirmcue")
        click(peer,respond)
        board(primary,"host-received",["solo","readycue","confirmcue"])
        assert grab(audience,"paired-audience-after").tobytes()==original.tobytes()
        front(host)
        click(host, badge(host, "show-stop"))
        board(secondary,"guest-cleared",[])
        board(primary,"host-local-only",["solo"])
        assert grab(audience,"paired-audience-end").tobytes()==original.tobytes()


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as temp:
        exercise(Path(temp),Path(sys.argv[2]).resolve())
