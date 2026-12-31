"""Refresh FreeShow's slide icon catalog from the pinned GPL source tree."""
import json
import re
from pathlib import Path
import sys
from xml.etree.ElementTree import fromstring

source=(Path(sys.argv[1])/"src/frontend/values/customIcons.ts").read_text()
source=re.sub(r"^\s*//.*$","",source,flags=re.M)
colors=dict(re.findall(r'^    (\w+):\s*"(#[0-9a-fA-F]{6})"',source,re.M))
paths=re.findall(r"^    (\w+):\s*'([^']+)'",source,re.M)
result=[]
for key,body in paths:
    if key=="empty":continue
    svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">'+body+'</svg>'
    fromstring(svg)
    result.append([key,colors.get(key,"#ffffff"),svg])
assert len(result)>110 and len(set(k for k,_,_ in result))==len(result)
print(len(result),"icons collected")
(Path(__file__).resolve().parents[1]/"assets/pictograms.json").write_text(json.dumps(result,indent=1)+"\n")
