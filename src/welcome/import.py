"""Refresh bundled setup and guide text from the pinned FreeShow checkout."""
import json
from pathlib import Path
import sys

base = Path(__file__).resolve().parent
upstream = Path(sys.argv[1]) / "public/lang"
names = json.loads((base / "../../assets/locales/names.json").read_text(encoding="utf-8"))
english = json.loads((upstream / "en.json").read_text(encoding="utf-8"))
keys = (
    "popup.initialize", "setup.good_luck", "setup.tips", "setup.change_later",
    "settings.language", "settings.use24hClock", "settings.data_location",
    "setup.get_started", "setup.restore_data"
)
# Use only descriptions that apply to the native desk. A dash delegates to
# instructions using matching native controls in tour.rs.
titles = (
    "projects projects project drawer drawer categories show_create show_create "
    "show drawer output output output editing end"
).split()
descriptions = (
    "start project_manage project_create project_list drawer drawer_search - "
    "create_show_button - - - show_slide output_window output_clear edit end"
).split()


def texts(bundle):
    def label(section, key):
        return bundle.get(section, {}).get(key) or english[section][key]

    setup = [label(*k.split(".")) for k in keys]
    tour = {
        "skip": label("guide", "skip"),
        "titles": [label("guide", "start")] + [label("guide_title", key) for key in titles],
        "body": [label("guide_description", key) if key != "-" else "" for key in descriptions],
    }
    return setup, tour


packs, guides = {}, {}
for code, _ in names:
    data = json.loads((upstream / (code + ".json")).read_text(encoding="utf-8"))
    packs[code], guides[code] = texts(data)

for name, payload in (("messages", packs), ("tour", guides)):
    target = base / (name + ".json")
    text = json.dumps(payload, ensure_ascii=False, indent=2) + "\n"
    if "--check" in sys.argv:
        if text != target.read_text(encoding="utf-8"):
            raise SystemExit(f"Outdated translations in {target}")
    else:
        target.write_text(text, encoding="utf-8")
