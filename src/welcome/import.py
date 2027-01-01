"""Refresh bundled setup strings from the pinned FreeShow source checkout."""
import json
from pathlib import Path
import sys

base = Path(__file__).resolve().parent
upstream = Path(sys.argv[1]) / "public/lang"
names = json.loads((base / "../../assets/locales/names.json").read_text(encoding="utf-8"))
keys = ("popup.initialize", "setup.good_luck", "setup.tips", "setup.change_later",
        "settings.language", "settings.use24hClock", "settings.data_location",
        "setup.get_started", "setup.restore_data")
packs = {}
for code, _ in names:
    bundle = json.loads((upstream / (code + ".json")).read_text(encoding="utf-8"))
    packs[code] = [bundle.get(section, {}).get(key) or packs["en"][i]
                   for i, (section, key) in enumerate(k.split(".") for k in keys)]

text = json.dumps(packs, ensure_ascii=False, indent=2) + "\n"
target = base / "messages.json"
if "--check" in sys.argv:
    assert text == target.read_text(encoding="utf-8")
else:
    target.write_text(text, encoding="utf-8")
