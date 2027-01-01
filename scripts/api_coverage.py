"""List upstream action names without a documented GPUI handler.

Run with a local checkout of FreeShow. This checks names only. It does not
assess payload shapes, authentication, behavior or end-to-end parity.
"""
from pathlib import Path
import re
import sys


def check(root):
    source = (root / "src/frontend/components/actions/api.ts").read_text(encoding="utf8")
    body = source.split("export const API_ACTIONS = {", 1)[1].split("\n}", 1)[0]
    actions = re.findall(r"^    ([a-z0-9_]+):", body, flags=re.M)
    if not actions or len(actions) != len(set(actions)):
        raise ValueError("Check the format of API_ACTIONS")
    local = Path(__file__).resolve().parents[1] / "src/api"
    doc = (local / "README.md").read_text(encoding="utf8")
    names = set(re.findall(r"`([a-z0-9_]+)`", doc))
    files = [local / f for f in ("mod.rs", "command.rs", "snapshot.rs", "projects.rs", "archive.rs", "thumbnails/request.rs")]
    handlers = set()
    for path in files:
        handlers.update(re.findall(r'"([a-z0-9_]+)"', path.read_text(encoding="utf8")))
    absent = [name for name in actions if name not in (names & handlers)]
    print(f"Matched {len(actions)-len(absent)} of {len(actions)} action names")
    print(f"{len(absent)} without a match")
    print("\n".join(absent))


if __name__ == "__main__":
    check(Path(sys.argv[1]))
