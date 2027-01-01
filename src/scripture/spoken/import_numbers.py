"""Extract only numeric vocabulary from the local ChurchApps/FreeShow checkout."""
import argparse
import json
from pathlib import Path
import re


def words(source):
    data = source / "src/frontend/ai/scripture"
    out = {}
    for file, sections in [
        ("numberDictionary", ["UNIT_WORDS", "TEEN_WORDS", "TENS_WORDS",
                              "ORDINAL_UNIT_WORDS", "SPECIAL_COMPLEX_NUMBERS",
                              "HUNDREDS_WORDS"]),
        ("referenceDictionary", ["BOOK_ORDINAL_PREFIX_MAP"]),
    ]:
        text = (data / (file + ".ts")).read_text(encoding="utf-8")
        for section in sections:
            group = text.split("export const " + section + ":", 1)[1].split("{", 1)[1].split("}", 1)[0]
            for line in group.splitlines():
                line = line.split("//", 1)[0].strip()
                if not line:
                    continue
                key, number = line.rstrip(",").rsplit(":", 1)
                word = key.strip().strip('"').replace("-", " ")
                if not re.fullmatch(r"[\w ]+", word) or not 0 < int(number) < 1000:
                    raise ValueError(line)
                out[word] = int(number)
    if len(out) < 200:
        raise ValueError("Incomplete numeric vocabulary")
    return json.dumps(out, ensure_ascii=False, sort_keys=True, indent=2) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    path = Path(__file__).with_name("numbers.json")
    data = words(args.source)
    if args.check:
        if data != path.read_text(encoding="utf-8"):
            raise SystemExit("numbers.json needs regeneration")
    else:
        path.write_text(data, encoding="utf-8")
