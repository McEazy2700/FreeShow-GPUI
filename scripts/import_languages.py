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
setup guide chat cloud captions performance interaction filter localization emitters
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
    "Chat": "chat.chat", "Send": "chat.send", "Themes": "settings.theme",
    "Mark played": "actions.mark_played", "Mark unplayed": "actions.mark_not_played",
    "Move earlier": "actions.backward", "Move later": "actions.forward",
    "Edit details": "menu.edit", "Streams": "live.audio_streams",
    "Show panels": "actions.toggle_panels", "Hide panels": "actions.toggle_panels",
    "Remove transitions": "remove.transition", "Remove auto advance": "remove.nextTimer",
    "Cut slide in half": "actions.cut_in_half", "Focus mode": "actions.focus_mode",
    "Exit Focus": "actions.focus_mode", "Stage window": "menu._title_stage",
    "View and edit keyboard shortcuts": "popup.shortcuts",
    "Save and quit": "popup.save_quit", "Camera box": "items.camera",
    "Clear slide timer": "clear.nextTimer", "Clear advance timer": "clear.nextTimer",
    "Clear all overlays": "clear.overlays",
    "Refresh": "preview.reload", "Drawing": "menu._title_draw",
    "Microphone": "live.microphones",
    "Audio stream": "popup.audio_stream", "Your answer": "interaction.answer",
    "Remove bindings": "actions.remove_binding", "Remove end marker": "remove.to_start",
    "Choose camera": "popup.choose_camera", "Assign shortcut": "popup.assign_shortcut",
    "Operator chat": "chat.chat", "Audience output": "settings.output_screen",
    "All slides": "show_at.always", "Forward": "actions.forward",
    "Caption feed": "items.captions", "Layers": "popup.active_layers",
    "Base": "themes.default", "Layer": "tools.item",
    "Scroll": "edit.scrolling", "Gap": "edit.gap",
}
# Preserve file extensions and product names; never interpolate user content.
FILE_LABELS = {
    "Export " + name: ("actions.export", name)
    for name in ("OpenLyrics", "SongBeamer", "SVG", "ChordPro", ".ics", ".fstheme",
                 "PowerPoint", "CSV", "JSON", "M3U8")
}
FILE_LABELS.update({
    "Import .ics": ("actions.import", ".ics"),
    "Import .fsstage": ("actions.import", ".fsstage"),
    "Import JSON": ("actions.import", "JSON"),
    "Save PNG": ("actions.save", "PNG"),
    "Remove QR code": ("actions.remove", "QR"),
    "Add QR code": ("settings.add", "QR"),
    "Insert SVG": ("settings.add", "SVG"),
    "Open Icecast": ("main.open", "Icecast"),
    "Plain lyrics (.txt)": ("remote.lyrics", "(.txt)"),
})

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
    "Import from clipboard": ("actions.import", "formats.clipboard"),
    "New show from text": ("new.show", "edit.text"),
    "Import shows folder": ("actions.import", "tabs.shows", "media.folder_type"),
    "Previous projects": ("media.previous", "remote.projects"),
    "Save project as": ("actions.save_to_file", "formats.project"),
    "Export project with media": ("actions.export", "formats.project", "tabs.media"),
    "Export slide image": ("actions.export", "tools.slide", "items.image"),
    "Export song text": ("actions.export", "remote.lyrics"),
    "Text with chords (.txt)": ("edit.text", "edit.chords"),
    "Show text handout (PDF)": ("menu.show", "edit.text"),
    "Project text handout (PDF)": ("formats.project", "edit.text"),
    "Import FreeShow template": ("actions.import", "formats.template"),
    "Select all slides": ("actions.selectAll", "export.slides"),
    "Mute main audio": ("actions.mute", "tabs.audio"),
    "Remove from layout": ("actions.remove", "show.arrangement"),
    "Remove from project": ("actions.remove", "formats.project"),
    "Remove empty folder": ("actions.remove", "conditions.empty", "media.folder_type"),
    "Enable in layout": ("actions.enable", "show.arrangement"),
    "Disable in layout": ("actions.disable", "show.arrangement"),
    "Loop to start after slide": ("media._loop", "presentation_control.start"),
    "Edit style": ("menu.edit", "edit.style"),
    "Edit speaker notes": ("menu.edit", "items.slide_notes"),
    "Reset positions": ("actions.reset", "edit.position"),
    "Save to slide": ("actions.save", "tools.slide"),
    "Loop slides": ("media._loop", "export.slides"),
    "Return to show": ("actions.back", "menu.show"),
    "Reload projects": ("preview.reload", "remote.projects"),
    "Audio files": ("tabs.audio", "settings.files"),
    "Add question": ("settings.add", "interaction.question"),
    "Duplicate action": ("actions.duplicate", "formats.action"),
    "Delete action": ("actions.delete", "formats.action"),
    "Delete drawing": ("actions.delete", "menu._title_draw"),
    "Delete overlay": ("actions.delete", "formats.overlay"),
    "Item animation": ("tools.item", "popup.animate"),
    "Preview animation": ("export.preview", "popup.animate"),
    "Clear and close": ("clear.general", "actions.close"),
    "Cancel chords": ("popup.cancel", "edit.chords"),
    "Cancel and clear": ("popup.cancel", "clear.general"),
    "Confirm delete": ("popup.confirm", "actions.delete"),
    "Confirm removal": ("popup.confirm", "actions.remove"),
    "Next source": ("media.next", "show.source"),
    "Stage link": ("menu.stage", "actions.link"),
    "Send to stage": ("chat.send", "menu.stage"),
    "Open audience output": ("main.open", "settings.output_screen"),
    "Open audiences": ("main.open", "settings.output_screen"),
    "Close audiences": ("actions.close", "settings.output_screen"),
    "Stage output": ("menu.stage", "stage.output"),
    "Open stage window": ("main.open", "menu._title_stage"),
    "Open stages": ("main.open", "menu.stage"),
    "Close stages": ("actions.close", "menu.stage"),
    "Stop video": ("media.stop", "items.video"),
    "Stop effect": ("media.stop", "items.effect"),
    "Stop items": ("media.stop", "tools.items"),
    "Create countdown": ("new.create", "timer.counter"),
    "Search projects": ("main.search", "remote.projects"),
    "Search shows": ("main.search", "tabs.shows"),
    "Song usage": ("show.song", "performance.usage"),
    "New profile name": ("new.profile", "inputs.name"),
    "Overlay text": ("formats.overlay", "edit.text"),
    "Import as new": ("actions.import", "new.create"),
    "Record audience video": ("example.recording", "items.current_output", "items.video"),
    "Organize shows and projects": ("actions.rearrange", "tabs.shows", "remote.projects"),
    "Organize": ("actions.rearrange", "tabs.shows"),
    "Show library": ("tabs.shows", "scripture.collections"),
    "Library": ("tabs.shows", "scripture.collections"),
    "Clear selection": ("clear.general", "theme.secondary-text"),
    "Disable video looping": ("actions.disable", "items.video", "media._loop"),
    "New category (optional)": ("new.category", "interaction.optional"),
    "Question or heading": ("interaction.question", "setup.or", "interaction.heading"),
    "Folder or project name": ("media.folder_type", "setup.or", "formats.project", "inputs.name"),
    "Text controls": ("edit.text", "menu.settings"),
    "Find by name or tag": ("actions.find", "inputs.name", "setup.or", "groups.tag"),
    "Include microphone": ("settings.add", "live.microphones"),
}

# Avoid translating arbitrary string fragments. Only construct reviewed
# captions from complete action and object names that have matching meaning.
for noun, key in {
    "audio": "items.audio", "video": "items.video", "captions": "items.captions",
    "visualizer": "items.visualizer", "source": "show.source", "stream": "popup.audio_stream",
    "image": "items.image", "metronome": "items.metronome", "clock": "items.clock",
    "microphone": "live.microphones", "microphones": "live.microphones", "text": "edit.text",
    "chat": "chat.chat", "timer": "items.timer", "password": "remote.password",
    "overlay": "formats.overlay", "chords": "edit.chords",
}.items():
    for verb, action in (("Add", "settings.add"), ("Remove", "actions.remove"),
                         ("Clear", "clear.general"), ("Copy", "actions.copy")):
        PAIRS.setdefault(f"{verb} {noun}", (action, key))
for noun, key in {
    "Action": "formats.action", "Category": "show.category", "Drawing": "menu._title_draw",
    "Playlist": "audio.playlists", "Source": "show.source", "Stage": "menu.stage",
    "Stream": "popup.audio_stream", "Style": "edit.style", "Template": "formats.template",
    "Theme": "formats.theme", "Timer": "items.timer", "Variable": "items.variable",
}.items():
    PAIRS[noun + " name"] = (key, "inputs.name")

SUFFIXES = {
    "Text with chords (.txt)": " (.txt)",
    "Show text handout (PDF)": " (PDF)",
    "Project text handout (PDF)": " (PDF)",
}

def read(source, code):
    return json.loads((source / "public/lang" / (code + ".json")).read_text(encoding="utf-8-sig"))

def sources():
    for path in sorted((ROOT / "src").rglob("*.rs")):
        if (path.name in {"operator.rs", "tests.rs", "locale.rs"}
                or "tests" in path.parts or "locale" in path.parts):
            continue
        yield path, path.read_text(encoding="utf-8").split("#[cfg(test)]\nmod tests {")[0]

def labels():
    found = set()
    for _, source in sources():
        for label in re.findall(r'"((?:[+‹] {1,2})?[A-Z][a-zA-Z0-9 +/–&.()%-]{0,49}(?:…|  ›)?)"', source):
            if not label.isupper() or label in {"MIDI", "BPM", "OSC"}:
                found.add(label)
    found.update(["+  Timer", "+  Event", "+  New", "minutes", "No slides"])
    return sorted(found)

def audit(catalog):
    # Count direct uses where our extraction is unambiguous. Other helpers,
    # expressions, interpolated strings and icon-only buttons are deliberately
    # excluded. This is not a percentage of all visible text in the app.
    coverage = {"tr": set(), "button": set(), "field": set(), "menus": set()}
    label = r'"([^"\\\n]+)"'
    for path, source in sources():
        coverage["tr"].update(re.findall(r'\btr\(\s*' + label, source))
        coverage["field"].update(re.findall(
            r'(?<![.\w])field\(\s*[^,\n]+,\s*' + label + r'\s*,\s*\d+\s*,', source))
        if path == ROOT / "src/ui.rs":
            coverage["button"].update(x for x in re.findall(
                r'\bbutton\(\s*cx,\s*"[^"\n]*",\s*' + label, source)
                if any(c.isalpha() for c in x))
            menus = source.partition("let (x, items) = match menu {")[2].partition("};")[0]
            coverage["menus"].update(re.findall(
                r'\(\s*' + label + r'\s*,\s*[A-Z]', menus))
    for source, candidates in coverage.items():
        missing = sorted(candidates - catalog.keys())
        print(f"{source}: {len(candidates)-len(missing)}/{len(candidates)} mapped")
        if missing:
            print("  unmatched:", " | ".join(missing))

def valid(word):
    return (isinstance(word,str) and 0<len(word.strip())<=120
            and not re.search(r"[{}<>\x00-\x1f\x7f-\x9f\u2028-\u202e\u2066-\u2069]|\$\d|%[ds]",word))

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
    parts = {key for group in PAIRS.values() for key in group}
    parts.update(key for key, _ in FILE_LABELS.values())
    for key in sorted(parts):
        if value(english, key) is None:
            raise ValueError(f"Missing upstream part {key}")
    return keys

def translation(data,label,keys):
    prefix = next((p for p in ("+  ", "+ ", "‹  ", "‹ ") if label.startswith(p)), "")
    plain = label.removeprefix(prefix).removesuffix("…").removesuffix("  ›")
    if plain in PAIRS and plain.casefold() not in keys:
        parts = [value(data, key) for key in PAIRS[plain]]
        if not all(parts):
            return None
        if "FreeShow" in plain:
            parts[-1] = "FreeShow " + parts[-1]
        result = " · ".join(parts) + SUFFIXES.get(plain, "")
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
    result = prefix + result
    if label.endswith("  ›"):
        result += "  ›"
    if label.endswith("…") and not result.endswith(("…","...")):
        result+="…"
    return result if valid(result) else None

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source",type=Path)
    parser.add_argument("--check",action="store_true",help="Verify that the generated files are current")
    parser.add_argument("--report", action="store_true",
                        help="Audit direct static captions and per-language coverage")
    args=parser.parse_args()
    data=(args.source/"src/frontend/utils/languageData.ts").read_text(encoding="utf-8").split("}",1)[0]
    locales=dict(re.findall(r'^    (\w+): "([^"]+)"',data,re.MULTILINE))
    if "en" not in locales:
        raise ValueError("Missing upstream locale list")
    english = read(args.source, "en")
    keys = make_keys(english)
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
    # Regional English files often repeat the base English phrases. Do not
    # turn natural native captions into composite synonyms for these packs.
    base = {label: translation(english, label, keys) for label in candidates}
    catalog = {}
    for code in ["en", *(k for k in locales if k != "en")]:
        entries=read(args.source,code)
        result={}
        resolved = 0
        for label in candidates:
            word=translation(entries,label,keys)
            if word is not None:
                resolved += 1
                if code=="en":
                    result[label]=label
                elif word != label and not (code.startswith("en_") and word == base[label]):
                    result[label]=word
        for key, term, fallback in [
            ("@show_verb", "profile.show", "Show"),
            ("@slide_motion", "transition.slide", "Slide"),
        ]:
            word = value(entries, term)
            if word:
                resolved += 1
                if code == "en" or word != fallback:
                    result[key] = word
        emit(code,result)
        if code=="en":
            catalog = result
            print(len(locales),"languages,",len(result),"English labels")
            if args.report:
                audit(catalog)
        elif args.report:
            print(f"{code}: {resolved}/{len(catalog)} available,"
                  f" {len(result)} distinct translations")
    emit("names",list(locales.items()))

if __name__=="__main__":
    main()
