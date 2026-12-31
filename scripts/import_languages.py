"""Build operator-label dictionaries from a local ChurchApps/FreeShow checkout."""
from pathlib import Path
import json
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
SOURCE = Path(sys.argv[1])
DEST = ROOT / 'assets' / 'locales'
DEST.mkdir(exist_ok=True)
language_data=(SOURCE/'src/frontend/utils/languageData.ts').read_text().split('}',1)[0]
locales=dict(re.findall(r'^    (\w+): "([^"]+)"',language_data,re.MULTILINE))

def messages(code):
    return json.loads((SOURCE/'public/lang'/(code+'.json')).read_text(encoding="utf-8-sig"))

# Keys are English operator labels. Prefer the top-level menu titles over
# tooltips, examples and dialogs that use the same words in other contexts.
english=messages("en")
keys={}
for section in ['menu','titlebar','tabs','tools','main','clear','context','actions','settings','edit','items','draw','stage','audio','timer','media','calendar','transition','show','preview','midi','output','timeline','inputs','list','popup','new','scripture','meta','clock','remove','create_show','sort','presentation_control','color']:
    for key,label in english[section].items():
        if isinstance(label,str) and 0<len(label)<=48 and '{' not in label and not key.startswith(('_','--')):
            keys.setdefault(label.lower(),(section,key))
labels=set()
for f in (ROOT/'src').rglob("*.rs"):
    source=f.read_text().split('#[cfg(test)]\nmod tests')[0]
    labels.update(re.findall(r'"([A-Z][a-zA-Z +/–-]{1,44}…?)"',source))
labels.update(['Language','Keyboard shortcuts','User interface','Clear all','Search…'])
for code in locales:
    entries=messages(code)
    result={}
    for label in sorted(labels):
        lookup=label.lower().removesuffix('…')
        if lookup not in keys:
            continue
        group,key=keys[lookup]
        word=entries.get(group,{}).get(key)
        if not isinstance(word,str) or not word.strip() or len(word)>120 or '{' in word:
            continue
        result[label]=word.strip()+('…' if label.endswith('…') else '')
    (DEST/(code+'.json')).write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
(DEST/'names.json').write_text(json.dumps(list(locales.items()),ensure_ascii=False,indent=2)+'\n')
print(len(locales),'languages,',len(json.loads((DEST/'en.json').read_text())),'English labels')
