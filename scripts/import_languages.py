"""Generate operator-label maps from a local ChurchApps/FreeShow checkout.

Run from this repository with python3 scripts/import_languages.py /path/to/FreeShow.
Only exact English labels and the reviewed aliases below are eligible. The
application, not the source scan, decides where translation is appropriate.
"""
from pathlib import Path
import argparse
import json
import re

ROOT = Path(__file__).resolve().parents[1]
DEST = ROOT / "assets" / "locales"

# Resolve homonyms in favor of the matching UI context. In particular the
# transition called Slide, list marker Number and verb Show are distinct.
SECTIONS = """
menu titlebar tabs main tools clear context actions settings edit items draw
stage audio timer media calendar transition show preview midi output inputs
list popup new scripture meta clock remove create_show sort presentation_control
color formats screen remote category groups animate profile themes variables
borders interval conditions export effect empty show_at live info timeline
""".split()
SOURCE_KEYS = {
    "Previous slide": "preview._previous_slide", "Previous show": "preview._previous_show",
    "Next show": "preview._next_show", "Start show": "preview._start",
    "Show": "menu.show", "Slide": "tools.slide", "Text": "edit.text",
    "Number": "variables.number", "Output": "stage.output", "Input": "midi.input",
    "Top": "screen.top", "Bottom": "screen.bottom", "Default": "themes.default",
    "Start": "presentation_control.start", "End": "inputs.end",
    "New show": "new.show", "Title": "meta.title", "Name": "inputs.name",
    "New": "new.create", "Back": "actions.back", "Full screen": "actions.fullscreen",
    "Keyboard shortcuts": "popup.shortcuts", "Quick edit": "show.text",
    "Add slide": "new.slide", "Edit text": "show.text", "Speaker notes": "items.slide_notes",
    "Grid": "show.grid", "Simple": "show.simple", "Grouped": "show.grouped",
    "Output displays": "settings.display_settings", "Show title": "show.name",
    "Smart split": "scripture.smart_split",
    "Center": "edit.align_center", "Strike": "edit._title_strikethrough",
    "Text box": "items.text", "Start date": "calendar.from_date",
    "End date": "calendar.to_date", "Event notes": "calendar.notes",
    "Event name": "calendar.name", "Every": "calendar.repeat_every",
    "Bring front": "actions.to_front", "Send back": "actions.to_back",
    "By line": "actions.line_reveal", "On click": "actions.click_reveal",
    "Next after media": "actions.next_after_media", "Pause all": "actions.pause_timers",
    "Stop all": "actions.stop_timers", "Create profile": "new.profile",
    "Local profiles": "settings.profiles", "Find text": "actions.find",
    "Replace with": "actions.replace", "Crossfade": "settings.audio_crossfade",
    "Position": "edit.position", "Type": "sort.type", "Size": "edit.size",
    "Loop": "media._loop", "Auto next": "media.auto_next", "Add media": "edit.choose_media",
    "Shadow": "edit.shadow", "Italic": "edit._title_italic", "Bold": "edit._title_bold",
    "Underline": "edit._title_underline", "Current": "groups.current",
    "Global": "groups.global", "Search scenes": "main.search",
}
# Preserve file extensions and product names; never interpolate user content.
FILE_LABELS = {
    "Export " + name: ("actions.export", name)
    for name in ("OpenLyrics", "SongBeamer", "SVG", "ChordPro", ".ics", ".fstheme")
}
FILE_LABELS["Import .ics"] = ("actions.import", ".ics")

# Pair existing upstream action and object labels with a section separator
# rather than imposing English word order in a translated sentence.
PAIRS = {
    "Import shows": ("actions.import", "tabs.shows"),
    "Export show": ("actions.export", "formats.show"),
    "Export project": ("actions.export", "formats.project"),
    "Edit slide": ("menu.edit", "tools.slide"),
    "Copy slide": ("actions.copy", "tools.slide"),
    "Cut slide": ("actions.cut", "tools.slide"),
    "Paste slide": ("actions.paste", "tools.slide"),
    "Duplicate slide": ("actions.duplicate", "tools.slide"),
    "Save event": ("actions.save", "calendar.event"),
    "Save timer": ("actions.save", "items.timer"),
    "Edit timer": ("menu.edit", "items.timer"),
    "Delete timer": ("actions.delete", "items.timer"),
    "Delete event": ("actions.delete", "calendar.event"),
    "Edit chords": ("menu.edit", "edit.chords"),
    "Export FreeShow project": ("actions.export", "formats.project"),
    "Clear scenes": ("clear.general", "tabs.scenes"),
    "Audio outputs": ("tabs.audio", "audio.outputs"),
    "Audio playlists": ("tabs.audio", "audio.playlists"),
    "Add chart": ("settings.add", "items.chart"),
}

def read(source, code):
    return json.loads((source / "public/lang" / (code + ".json")).read_text(encoding="utf-8-sig"))

def labels():
    found = set()
    for path in (ROOT / "src").rglob("*.rs"):
        if path.name in {"operator.rs","tests.rs","locale.rs"}:
            continue
        source = path.read_text(encoding="utf-8").split("#[cfg(test)]\nmod tests {")[0]
        for label in re.findall(r'"([A-Z][a-zA-Z0-9 +/–&.%-]{0,49}…?)"', source):
            if not label.isupper() or label in {"MIDI","BPM","OSC"}:
                found.add(label)
    found.update(["+  Timer","+  Event","+  New","minutes"])
    return sorted(found)

def valid(word):
    return (isinstance(word,str) and 0<len(word.strip())<=120
            and not re.search(r"[{}<>\x00-\x1f]|\$\d|%[ds]",word))

def value(data,key):
    group,part=key.split(".",1)
    raw=data.get(group,{}).get(part)
    return raw.strip() if valid(raw) else None

def make_keys(english):
    keys={}
    for section in SECTIONS:
        for name,label in english[section].items():
            if valid(label) and not name.startswith(("_","--")):
                keys.setdefault(label.strip().casefold(),section+"."+name)
    for label,key in SOURCE_KEYS.items():
        if value(english,key) is None:
            raise ValueError(f"Missing upstream label {key} for {label}")
        keys[label.casefold()]=key
    for parts in PAIRS.values():
        for key in parts:
            if value(english,key) is None:
                raise ValueError(f"Missing upstream part {key}")
    return keys

def translation(data,label,keys):
    plain = label.removesuffix("…").removeprefix("+  ")
    if plain in PAIRS:
        action,subject=(value(data,k) for k in PAIRS[plain])
        if not action or not subject:
            return None
        result=action+" · "+("FreeShow " if "FreeShow" in plain else "")+subject
    elif plain in FILE_LABELS:
        key,extension=FILE_LABELS[plain]
        action=value(data,key)
        if not action:
            return None
        result=action+" "+extension
    else:
        key=keys.get(plain.casefold())
        if not key:
            return None
        result=value(data,key)
    if not result:
        return None
    if label.startswith("+  "):
        result="+  "+result
    if label.endswith("…") and not result.endswith(("…","...")):
        result+="…"
    return result if valid(result) else None

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    parser.add_argument("--check",action="store_true",help="Verify that the generated files are current")
    args=parser.parse_args()
    data=(args.source/"src/frontend/utils/languageData.ts").read_text(encoding="utf-8").split("}",1)[0]
    locales=dict(re.findall(r'^    (\w+): "([^"]+)"',data,re.MULTILINE))
    if "en" not in locales:
        raise ValueError("Missing upstream locale list")
    keys=make_keys(read(args.source,"en"))
    candidates=labels()
    DEST.mkdir(exist_ok=True)
    def emit(code,payload):
        path=DEST/(code+".json")
        text=json.dumps(payload,indent=2,ensure_ascii=False)+"\n"
        if args.check:
            if path.read_text(encoding="utf-8")!=text:
                raise SystemExit(f"{path} needs regeneration")
        else:
            path.write_text(text,encoding="utf-8")
    for code in locales:
        entries=read(args.source,code)
        result={}
        for label in candidates:
            word=translation(entries,label,keys)
            if word is not None:
                if code=="en":
                    result[label]=label
                elif word!=label:
                    result[label]=word
        verb=value(entries,"profile.show")
        if verb and (code=="en" or verb!="Show"):
            result["@show_verb"]=verb
        emit(code,result)
        if code=="en":
            print(len(locales),"languages,",len(result),"English labels")
    emit("names",list(locales.items()))

if __name__=="__main__":
    main()
