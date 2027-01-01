"""Check two independent GPUI processes on scripts/live_api.py's private X display."""
import os
import subprocess
import tempfile
import time

from selection import click
from startup import close_window
from visual import OUT, grab, send, wait_for, window


def exercise(binary, clipboard, token, query, command):
    with tempfile.TemporaryDirectory() as home:
        child=subprocess.Popen([binary,"--remote"], env={**os.environ,"XDG_DATA_HOME":home})
        try:
            remote=wait_for(lambda:window("FreeShow • Remote"))
            def read(label,word):
                grab(remote,"client-"+label)
                text=subprocess.check_output(["tesseract",str(OUT/("client-"+label+".png")),
                    "stdout","--psm","6"],text=True,stderr=subprocess.DEVNULL).upper()
                assert "PRIVATE" not in text and token.upper() not in text
                return word in text
            wait_for(lambda:read("landing","CONNECT"))
            click(remote,(110,80))
            wait_for(lambda:read("mode","SOCKET"))
            # Paste from the disposable host. No screenshots of the password
            # entry, clipboard, settings window or desktop.
            click(remote,(82,30))
            for key in "127.0.0.1:5505":
                send({".":"period",":":"Shift_L+semicolon"}.get(key,key))
            click(remote,(76,78))
            assert clipboard.wait_for_text()==token
            send("Control_L+v")
            time.sleep(.6)
            click(remote,(464,32))
            def at(n):
                slide=query("get_output")["slide"]
                return slide and slide["id"]=="demo" and slide["index"]==n
            # REST independently checks the presenting process. First wait
            # for a command response before capturing the connected view.
            time.sleep(2)
            send("Right")
            wait_for(lambda:at(1))
            wait_for(lambda:read("second","VOICE"))
            command("lock_output",value=True)
            wait_for(lambda:read("locked","LOCKED"))
            send("End")
            time.sleep(.7)
            assert at(1)
            command("lock_output",value=False)
            wait_for(lambda:read("unlocked","FREESHOW"))
            send("End")
            wait_for(lambda:at(3))
            wait_for(lambda:read("repeat","GATHER"))
            send("Home")
            wait_for(lambda:at(0))
            wait_for(lambda:read("first","GATHER"))
            click(remote,(355,31))
            wait_for(lambda:read("list","CHOOSE"))
            click(remote,(146,169))
            wait_for(lambda:at(1))
            wait_for(lambda:read("take","VOICE"))
            send("F1")
            wait_for(lambda:query("get_output")["slide"] is None)
            close_window(remote)
            assert child.wait(timeout=12)==0
            print("Two-process native Remote navigation, output lock, repeat, list and clear passed",flush=True)
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=12)
