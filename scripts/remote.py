"""Drive the standalone native controller against a synthetic loopback host."""
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from visual import OUT, x, xt, display, window, wait_for, grab
from panes import drag
from startup import close_window

token = "abcdef01" * 4
calls = []
received = []
reads = []
class Host(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *args):
        pass

    def reply(self, data):
        body = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == f"/{token}/state":
            calls.append(self.path)
            self.reply(dict(current="Welcome" if not received else "Afternoon",next="Break",timer="00:10",
                       slide=1 if not received else 4,locked=False,navigator=75 if len(received)<2 else None))
        elif self.path == f"/{token}/list/75":
            reads.append(self.path)
            self.reply([dict(index=i,caption=f"Session   •   {name}") for i,name in
                [(0,"Welcome"),(3,"Afternoon"),(4,"Break")]]+
                [dict(index=i,caption="Reading") for i in range(5,5000)])
        else:
            self.send_error(404)

    def do_POST(self):
        received.append(self.path)
        self.reply({})

def enter(address):
    for char in address:
        keys = {":":["Shift_L","semicolon"],"/":["slash"],".":["period"]}.get(char,[char])
        codes = [x.XKeysymToKeycode(display,x.XStringToKeysym(k.encode())) for k in keys]
        for down in [1,0]:
            for code in (codes if down else reversed(codes)):
                xt.XTestFakeKeyEvent(display,code,down,0)
        x.XFlush(display)
        time.sleep(.105)

def exercise(app):
    win=wait_for(lambda:window("FreeShow • Remote"))
    time.sleep(1)
    initial=grab(win,"remote-start")
    assert initial.size==(530,530),initial.size
    def click(x,y):
        drag(win,(x,y),(x,y))
    def check(name,word):
        grab(win,name)
        raw=subprocess.check_output(["tesseract",str(OUT/(name+".png")),"stdout","--psm","6"],
            text=True,stderr=subprocess.DEVNULL).upper()
        return word in raw
    wait_for(lambda:check("remote-start","CONNECT"))
    click(152,38)
    enter(f"http://127.0.0.1:{server.server_port}/{token}")
    time.sleep(1.2)
    grab(win,"remote-entry")
    click(472,35)
    time.sleep(1)
    grab(win,"remote-connected")
    wait_for(lambda:len(calls)>1)
    wait_for(lambda:check("remote-live","WELCOME"))
    click(360,35)
    wait_for(lambda:check("remote-list","AFTERNOON"))
    click(147,170)
    wait_for(lambda:received)
    assert received==[f"/{token}/take/75/3"],received
    wait_for(lambda:check("remote-take","AFTERNOON"))
    assert len(reads)==1
    close_window(win)
    assert app.wait(timeout=10)==0
    print("Native remote verified revision, single list transfer and original cue index",flush=True)

with tempfile.TemporaryDirectory() as home, HTTPServer(("127.0.0.1",0),Host) as server:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    app=subprocess.Popen([sys.argv[2],"--remote"],env={**os.environ,"XDG_DATA_HOME":home})
    try:
        exercise(app)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
        server.shutdown()
