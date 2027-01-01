"""Exercise a real, password-authenticated loopback client on a disposable desktop.
Uses GTK's clipboard on the private Xvfb display. Never print the password
or capture the API settings page. Use the same display as desktop-test.sh.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from controller_edits import exercise as edit_service
import time
from visual import OUT, ROOT, display, grab, wait_for, window, x
from startup import close_window
from selection import click
import http.client
import socket
import gi
gi.require_version("Gtk","3.0")
from gi.repository import Gtk,Gdk
with tempfile.TemporaryDirectory() as data, (OUT/"api-app.log").open("wb") as log:
    profile=Path(data)/"FreeShow-GPUI"
    path=Path(data)/"demo.fsproject"
    doc=json.loads((ROOT/"tests/rehearsal/response.show").read_text())
    show=doc[1]
    main=show["layouts"]["main"]
    show["layouts"]["short"]={"name":"Short","slides":main["slides"][:2]}
    main["timeline"]={"actions":[{"time":t,"type":"slide","id":"key-"+str(i),"name":"Reading "+str(i),"data":{"index":i,"id":cue["id"]}} for i,(t,cue) in enumerate(zip([0,10000,20000,30000],main["slides"]))]}
    show["slides"]["response1"]["items"][0]["lines"][0]["text"][0]["value"]="GROUP {$count}"
    show.setdefault("meta", {})["key"]="C"
    show["slides"]["response1"]["items"][0]["lines"][0]["chords"]=[{"id":"one","pos":1,"key":"C"}]
    variables={"n":{"name":"Count","type":"number","number":4,"step":2}}
    path.write_text(json.dumps(dict(name="Local lab",cols=4,shows=[dict(key="demo",data=show)],
        interchange_data=dict(manifest=dict(project=dict(id="main"),variables=variables,
            interactions={"survey":{"name":"Short survey","inputs":[{"question":"Ready?","type":"text"},{"question":"Why?","type":"text"}]}})))))
    playback=None
    if os.environ.get("FREESHOW_PLAYBACK_TEST")=="1":
        import runpy
        playback=runpy.run_path(str(ROOT/"src/api/playback/exercise.py"))
        playback["fixture"](profile,path)
    raw=path.read_bytes()
    edition=profile/"scripture"/"edition-Study.json"
    edition.parent.mkdir(parents=True)
    edition.write_text(json.dumps([["John 3:1","FIRST READING"],["John 3:2","SECOND READING"],["John 3:3","THIRD READING"]]))
    for port in (5505,5506):
        with socket.socket() as probe:
            probe.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
            probe.bind(("127.0.0.1",port))
    app=subprocess.Popen([Path(sys.argv[2]).resolve(),path],env={**os.environ,"XDG_DATA_HOME":data},stdout=log,stderr=log)
    try:
        desk=wait_for(lambda:window("FreeShow GPUI"))
        wait_for(lambda:(profile/"session.json").exists())
        time.sleep(2.5)
        def hit(a,b,label=None):
            click(desk,(a,b))
            if label:
                time.sleep(.45)
                grab(desk,"api-"+label)
        hit(1185,52)
        time.sleep(1)
        hit(630,221)
        time.sleep(1)
        hit(481,343)
        clip=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        token=wait_for(clip.wait_for_text)
        assert token and len(token)==32 and all(c in "0123456789abcdef" for c in token)
        hit(780,343)
        def ready():
            with socket.socket() as sock:
                sock.settimeout(.35)
                return sock.connect_ex(("127.0.0.1",5506))==0
        wait_for(ready)
        def send_cmd(action,code=204,**kwargs):
            connection=http.client.HTTPConnection("127.0.0.1",5506,timeout=6)
            try:
                connection.request("POST","/",body=json.dumps(dict(action=action,**kwargs)),headers={"Authorization":"Bearer "+token, "Content-Type":"application/json"})
                response=connection.getresponse()
                body=response.read()
                assert response.status==code,(action,response.status,code,len(body))
                if body:
                    assert token.encode() not in body
                    return json.loads(body).get("data")
            finally:
                connection.close()
        def query(action,**opts):
            return send_cmd(action,200,**opts)
        state=query("get_state")
        assert state["showId"]=="demo",state
        print("Connected",flush=True)
        if os.environ.get("FREESHOW_REMOTE_TEST")=="1":
            import runpy
            send_cmd("first_slide")
            runpy.run_path(str(ROOT/"src/controller/desktop.py"))["exercise"](
                Path(sys.argv[2]).resolve(),clip,token,query,send_cmd)
            # The next exercise approves exactly the first occurrence.
            send_cmd("first_slide")
            assert query("get_output")["slide"]["index"]==0
            send_cmd("clear_all")
            x.XRaiseWindow(display,int(desk,16))
            x.XSetInputFocus(display,int(desk,16),2,0)
            x.XFlush(display)
        if playback:
            playback["exercise"](desk,query,send_cmd,profile,path)
        hit(449,52)
        time.sleep(.45)
        import runpy
        runpy.run_path(str(ROOT/"src/slide_image/controller.py"))["exercise"](desk,query,send_cmd)
        edit_service(query,send_cmd)
        send_cmd("interaction_start",id="survey")
        send_cmd("interaction_next",id="survey")
        send_cmd("interaction_next",id="survey")
        send_cmd("interaction_previous",id="survey")
        send_cmd("interaction_stop",400,id="wrong")
        send_cmd("interaction_stop",id="survey")
        send_cmd("start_metronome",400,tempo=800)
        send_cmd("start_metronome",tempo=96,beats=3)
        send_cmd("id_start_effect",400,id="unknown")
        send_cmd("id_start_effect",id="ocean")
        send_cmd("clear_all")
        print("Question navigation, metronome and effects passed",flush=True)
        send_cmd("toggle_output",id="audience",value=True)
        audience=wait_for(lambda:window("FreeShow • Output"))
        wait_for(lambda:"IsViewable" in subprocess.check_output(["xwininfo","-id",audience],text=True))
        time.sleep(.6)
        def confirm(case,word):
            def match():
                frame=grab(audience,"api-"+case)
                text=subprocess.check_output(["tesseract",str(OUT/("api-"+case+".png")),"stdout","--psm","6"],text=True,stderr=subprocess.DEVNULL).upper()
                assert "PRIVATE" not in text
                return frame if word in text else None
            frame=wait_for(match)
            print(case,word,flush=True)
            return frame.tobytes()
        send_cmd("first_slide")
        first=confirm("first","GATHER")
        def transposed(key):
            source=json.loads((profile/"session.json").read_text())["shows"][0]["data"]
            annotation=source["slides"]["response1"]["items"][0]["lines"][0]["chords"][0]
            return source["meta"]["key"]==key and annotation==dict(id="one",pos=1,key=key)
        send_cmd("transpose_show_up",id="active")
        wait_for(lambda:transposed("C#"))
        assert grab(audience,"api-transpose-up").tobytes()==first
        send_cmd("transpose_show_down",id="demo")
        wait_for(lambda:transposed("C"))
        assert grab(audience,"api-transpose-down").tobytes()==first
        print("Chords, show key and held audience frame passed",flush=True)
        assert query("get_variable",id="n")["value"]==4
        outputs=query("get_outputs")
        assert [o["id"] for o in outputs]==["audience","stage"]
        assert outputs[0]["active"] and not outputs[1]["active"]
        assert any(t["id"]=="key" for t in query("get_output_styles"))
        assert any(t["id"]=="default" for t in query("get_stage_layouts"))
        send_cmd("change_output_style",400,outputId="stage",styleId="key")
        send_cmd("change_stage_output_layout",400,outputId="audience",stageLayoutId="default")
        send_cmd("change_stage_output_layout",stageLayoutId="default")
        assert query("get_outputs")[1]["stageLayoutId"]=="default"
        send_cmd("change_stage_output_layout",stageLayoutId="follow",outputId="stage")
        assert grab(audience,"api-unchanged").tobytes()==first
        send_cmd("change_output_style",outputId="audience",styleId="key")
        def green():
            img=grab(audience,"api-key")
            pixels=img.getcolors(img.width*img.height)
            return any(c==(0,255,0) and n>img.width*img.height*.6 for n,c in pixels)
        wait_for(green)
        send_cmd("id_select_output_style",id="original")
        wait_for(lambda:grab(audience,"api-original").tobytes()==first)
        send_cmd("change_transition",id="text",type="none",duration=0)
        for speed in (-1.0,0,1.0):
            send_cmd("change_slide_timeline_speed",value=speed)
        send_cmd("change_slide_timeline_speed",400,value=20)
        print("Output isolation, chroma key, pixel-exact reset and playback settings passed",flush=True)
        send_cmd("change_variable",id="n",key="increment")
        assert query("get_variable",id="n")["value"]==6
        live=confirm("updated","GROUP 6")
        assert live!=first
        send_cmd("mark_active_as_played",value=True)
        assert query("get_project")["shows"][0]["played"]==True
        send_cmd("unmark_all_as_played")
        assert query("get_project")["shows"][0]["played"]==False
        send_cmd("edit_timer",id="default",key="start",value=120)
        assert next(t for t in query("get_timers") if t["id"]=="default")["start"]==120
        assert grab(audience,"api-held").tobytes()==live
        send_cmd("lock_output",value=True)
        for action,options in [("change_variable",dict(id="n",key="increment")),("change_draw_zoom",dict(size=200)),("start_timeline",{}),("edit_timer",dict(id="default",key="start",value=60)),("mark_active_as_played",dict(value=True)),("next_slide",{}),("change_output_style",dict(styleId="key")),
                ("change_stage_output_layout",dict(stageLayoutId="default")),
                ("change_slide_timeline_speed",dict(value=0)),("disable_slide",dict(index=2,value=True)),
                ("start_scripture",dict(reference="John 3:1"))]:
            send_cmd(action,423,**options)
        assert grab(audience,"api-locked").tobytes()==live
        assert query("get_variable",id="n")["value"]==6
        send_cmd("lock_output",value=False)
        print("Marks, timer changes, lock and unlock passed",flush=True)
        send_cmd("start_timeline")
        send_cmd("pause_timeline")
        send_cmd("set_timeline_time",seconds=10)
        assert grab(audience,"api-paused").tobytes()==live
        send_cmd("start_timeline")
        confirm("second","VOICE")
        send_cmd("set_timeline_time",seconds=20)
        third=confirm("third","LISTEN")
        send_cmd("stop_timeline")
        assert query("get_state")["live"]["number"]==3
        x.XRaiseWindow(display,int(desk,16))
        x.XSetInputFocus(display,int(desk,16),2,0)
        x.XFlush(display)
        time.sleep(.4)
        hit(449,52,"returned")
        send_cmd("change_draw_zoom",size=150,x=50,y=50)
        wait_for(lambda:grab(audience,"api-zoom").tobytes()!=third)
        send_cmd("change_draw_zoom",size=100)
        wait_for(lambda:grab(audience,"api-reset").tobytes()==third)
        send_cmd("clear_all")
        wait_for(lambda:max(hi for _,hi in grab(audience,"api-clear").getextrema())==0)
        refs=query("get_show_layout",id="demo")
        send_cmd("disable_slide",400,index=1,value=True)
        assert query("get_show_layout",id="demo")==refs
        hit(449,52,"arrangement")
        send_cmd("disable_slide",index=1,value=True)
        assert query("get_show_layout",id="demo")[1]["data"]["disabled"]
        send_cmd("disable_slide",index=1,value=False)
        assert query("get_show_layout",id="demo")==refs
        send_cmd("add_group",groupId=refs[0]["id"],showId="demo")
        assert len(query("get_show_layout",id="demo"))==len(refs)+1
        send_cmd("rearrange_groups",showId="demo",**{"from":len(refs),"to":1})
        assert query("get_show_layout",id="demo")[1]["id"]==refs[0]["id"]
        send_cmd("change_layout",showId="demo",layoutId="short")
        assert query("get_show_layout",id="demo")==refs[:2]
        send_cmd("change_layout",showId="demo",layoutId="main")
        assert len(query("get_show_layout",id="demo"))==len(refs)+1
        before=query("get_show_layout",id="demo")
        send_cmd("set_next_slide_timer",value=7)
        timed=query("get_show_layout",id="demo")
        assert [row["id"] for row in timed]==[row["id"] for row in before]
        assert all(row["data"]["nextTimer"]==7 for row in timed)
        assert timed[-1]["data"]["end"] and not any(r["data"]["end"] for r in timed[:-1])
        assert max(hi for _,hi in grab(audience,"api-timed-layout").getextrema())==0
        send_cmd("set_next_slide_timer",value=0)
        assert query("get_show_layout",id="demo")==before
        print("Arrangement edits, repeated timers, private output and occurrence flags passed",flush=True)
        send_cmd("start_scripture",id="Study",reference="John 3:1",play=False)
        time.sleep(1)
        assert max(hi for _,hi in grab(audience,"api-scripture-preview").getextrema())==0
        send_cmd("start_scripture",id="Study",reference="43.3.1",play=True)
        confirm("scripture-first","FIRST")
        send_cmd("scripture_next")
        confirm("scripture-next","SECOND")
        send_cmd("scripture_previous")
        confirm("scripture-previous","FIRST")
        send_cmd("clear_all")
        close_window(desk)
        assert app.wait(timeout=15)==0
        assert path.read_bytes()==raw
        saved=json.loads((profile/"session.json").read_text())
        assert saved["interchange_data"]["manifest"]["variables"]["n"]["number"]==6
        print("Timeline, zoom, clear, close and project persistence passed",flush=True)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)
