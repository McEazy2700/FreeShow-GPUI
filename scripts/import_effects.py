"""Read the static preset objects from FreeShow without evaluating source code."""
import json
import pathlib
import re
import sys
src=pathlib.Path(sys.argv[1])/"src/frontend/utils/createData.ts"
data=src.read_text().split("function getDefaultEffects() {",1)[1].split("return a",1)[0]
entries=[]
for key, body in re.findall(r'^    a\.(\w+) = (\{.*?^    \})',data,re.S|re.M):
    body=re.sub(r'//[^\n]*| as any(?:\[\])?', '',body)
    body=re.sub(r'([{,]\s*)(\w+):',r'\1"\2":',body)
    entries.append(dict(id=key,**json.loads(body)))
assert len(entries)>=5
out=pathlib.Path(__file__).resolve().parents[1]/'src/effects/presets.json'
out.write_text(json.dumps(entries,separators=(",",":"))+"\n")
print(len(entries),"presets")
