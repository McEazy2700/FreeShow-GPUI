"""Alternating launch comparison. Fresh private user directories each time."""
import json, os, re, subprocess, sys, tempfile, time
from pathlib import Path
if os.environ.get("FREESHOW_TEST_DISPLAY") != os.environ["DISPLAY"]:
    raise SystemExit("Use an isolated X11 display")
out=Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
bins={"upstream":Path(sys.argv[2]).resolve(strict=True),"native":Path(sys.argv[3]).resolve(strict=True)}
def children(pid):
    current={pid}
    ps=subprocess.check_output(["ps","-eo","pid=,ppid=,stat="],text=True).splitlines()
    while True:
        n=len(current)
        for s in ps:
            key,parent,state=s.split()
            if int(parent) in current and state[0]!="Z":current.add(int(key))
        if n==len(current):return current
def measure(pid):
    ids=children(pid)
    rss=pss=got=0
    for key in ids:
        base=Path("/proc")/str(key)
        try:
            rss+=int(re.search(r"VmRSS:\s+(\d+)",(base/"status").read_text())[1])
            pss+=int(re.search(r"\nPss:\s+(\d+)",(base/"smaps_rollup").read_text())[1])
            got+=1
        except (OSError,TypeError):
            continue
    return dict(processes=len(ids),rss_sum_kib=rss,pss_kib=pss if got==len(ids) else None,pss_readable=got)
def mapped():
    tree=subprocess.check_output(["xwininfo","-root","-tree"],text=True)
    for win,title,w,h in re.findall(r'(0x[0-9a-f]+) "(FreeShow[^"]*)":.*?\s(\d+)x(\d+)\+',tree):
        if int(w)<800 or int(h)<500: continue
        info=subprocess.run(["xwininfo","-id",win],capture_output=True,text=True)
        if "IsViewable" in info.stdout:return win,int(w),int(h)
def one(name,n):
    label=f"{name}-{n}"
    with tempfile.TemporaryDirectory() as home,(out/(label+".log")).open("wb") as log:
        env={k:os.environ[k] for k in ("DISPLAY","XAUTHORITY","PATH","DBUS_SESSION_BUS_ADDRESS","XDG_RUNTIME_DIR","LP_NUM_THREADS") if k in os.environ}
        env.update(HOME=home,LANG="C.UTF-8",XDG_SESSION_TYPE="x11")
        cmd=[str(bins[name])]
        if name=="upstream":cmd+=["--disable-setuid-sandbox","--disable-background-networking","--disable-component-update"]
        else:
            env.update({k:os.environ[k] for k in ("LD_LIBRARY_PATH","VK_ICD_FILENAMES","GST_PLUGIN_PATH","GST_PLUGIN_SYSTEM_PATH","GST_PLUGIN_SCANNER") if k in os.environ})
        start=time.monotonic()
        child=subprocess.Popen(cmd,env=env,stdout=log,stderr=log,start_new_session=True)
        try:
            while True:
                win=mapped()
                if win:break
                assert child.poll() is None and time.monotonic()-start<24,label
                time.sleep(.05)
            key,w,h=win
            ms=round((time.monotonic()-start)*1000)
            time.sleep(10)
            data=measure(child.pid)
            assert child.poll() is None and data["rss_sum_kib"]>0
            key,w,h=mapped()
            subprocess.run(["import","-window",key,str(out/(label+".png"))],check=True)
            return dict(name=name,run=n,window_ms=ms,width=w,height=h,**data)
        finally:
            if child.poll() is None:
                child.terminate()
                try:child.wait(timeout=4)
                except subprocess.TimeoutExpired:child.kill();child.wait()
            time.sleep(.6)
result=[]
for i in range(1,int(sys.argv[4])+1):
    for app in (["native","upstream"] if i%2 else ["upstream","native"]):
        row=one(app,i)
        print(row,flush=True)
        result.append(row)
        (out/"pairs.json").write_text(json.dumps(result,indent=2))
