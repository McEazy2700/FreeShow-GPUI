"""Native project tag and autosave exercise. Run inside desktop-test.sh's isolated Xvfb."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts"))
from selection import click
from startup import close_window, existing_operator
from visual import OUT, display, grab, item, send, wait_for, window, x


def fixture(path):
    shows = []
    for key, name, words, assigned in (
        ("doors", "Welcome", "Front desk", ["lobby"]),
        ("rooms", "Rooms", "West wing", ["team"]),
        ("break", "Break", "Main hall", ["lobby", "team"]),
    ):
        slide = dict(group="Intro", settings={"color": "#173359"},
                     items=[item(words)], notes="Stage cue " + key)
        data = dict(name=name, quickAccess=dict(number="042", tags=assigned),
                    slides=dict(page=slide), settings=dict(activeLayout="main"),
                    layouts=dict(main=dict(name="Main", slides=[{"id": "page"}])))
        shows.append(dict(key=key, data=data))
    labels = {"lobby": dict(name="Lobby", color="#ffde32"),
              "team": dict(name="Team", color="#b581ff")}
    tags = {"show": labels, "media": {"team": {"name": "Media only"}}}
    project = dict(name="Staff briefing", shows=shows, cols=4,
                   interchange_data=dict(manifest=dict(project=dict(id="p"), tags=tags)))
    path.write_text(json.dumps(project), encoding="utf-8")


def before_saved(file):
    if file.exists():
        return json.loads(file.read_text(encoding="utf-8"))


@contextmanager
def operator(binary, folder, project=None):
    env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
               FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2", MESA_GLTHREAD="false")
    args = [binary, project] if project else [binary]
    with (OUT / "tags.log").open("ab") as log:
        app = subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def ready():
                if app.poll() is not None:
                    raise RuntimeError("FreeShow exited before tag review")
                try:
                    return window("FreeShow GPUI - Frame ready")
                except subprocess.CalledProcessError:
                    return None
            desk = wait_for(ready)
            wait_for(lambda: before_saved(folder / "FreeShow-GPUI/session.json"))
            time.sleep(.8)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.3)
            send("Home")
            send("Control_L+f")
            time.sleep(.65)
            yield desk
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


def row_colors(pic):
    """Read the small solid tag swatches only in the drawer's result rows."""
    colors = {"lobby": (255, 222, 50), "team": (181, 129, 255),
              "crew": (73, 221, 173)}
    lines = []
    region = pic.crop((0, pic.height - 129, pic.width, pic.height - 24))
    for y in range(region.height):
        palette = region.crop((0, y, region.width, y+1)).getcolors(region.width)
        found = {name for count, color in palette if count >= 6
                 for name, target in colors.items()
                 if all(abs(c - t) <= 1 for c, t in zip(color, target))}
        if found:
            if lines and lines[-1][0] == y-1:
                lines[-1][1].update(found)
                lines[-1][0] = y
            else:
                lines.append([y, found])
    return [labels for _, labels in lines]


def exercise(binary, folder):
    existing_operator(folder)
    project = folder / "briefing.fsproject"
    fixture(project)
    source = project.read_bytes()
    state = folder / "FreeShow-GPUI/session.json"
    original = [{"lobby"}, {"team"}, {"team", "lobby"}]
    tagged = [{"lobby", "crew"}, *original[1:]]

    def labels():
        return before_saved(state)["interchange_data"]["manifest"]["tags"]["show"]

    def assignments():
        return [s["data"]["quickAccess"]["tags"] for s in before_saved(state)["shows"]]

    def rows(case, expected):
        def rendered():
            image = grab(desk, "tags-" + case)
            return image if row_colors(image) == expected else None
        return wait_for(rendered)

    def tap(left, bottom=150):
        click(desk, (left, height-bottom))

    def type_word(word):
        for key in word:
            send(key)

    def check_panel(case, color=(99, 187, 255)):
        def painted():
            pic = grab(desk, "tags-" + case)
            # The color button's swatch indicates which tag is being edited.
            patch = pic.crop((487, height-164, 556, height-137))
            return sum(n for n, c in patch.getcolors(3000)
                       if all(abs(v-t) <= 1 for v, t in zip(c, color))) >= 32
        wait_for(painted)

    with operator(binary, folder, project) as desk:
        width, height = rows("initial", original).size
        assert (width, height) in {(1248, 748), (1260, 760)}
        tap(578)
        check_panel("open")
        tap(250)
        type_word("desk")
        tap(502)
        check_panel("palette", (73, 221, 173))
        tap(607)
        wait_for(lambda: len(labels()) == 3)
        new_id, = labels().keys() - {"team", "lobby"}
        assert labels()[new_id] == dict(name="desk", color="#49ddad")
        assert assignments() == [["lobby", new_id], ["team"], ["lobby", "team"]]
        check_panel("created")

        tap(width-96, 112)
        check_panel("editing", (73, 221, 173))
        tap(250)
        send("Control_L+a")
        type_word("crew")
        tap(607)
        wait_for(lambda: labels()[new_id]["name"] == "crew")
        check_panel("renamed")
        tap(width-164, 112)
        wait_for(lambda: assignments()[0] == ["lobby"])
        assert new_id in labels()
        tap(width-164, 112)
        wait_for(lambda: assignments()[0] == ["lobby", new_id])

        # Select Lobby and Team. Only the third show has both colors.
        tap(width-248, 77)
        tap(width-216, 42)
        check_panel("filters")
        tap(45)
        rows("intersection", [{"team", "lobby"}])
        tap(755)
        rows("all", tagged)
        send("Control_L+f")
        send("Shift_L+3")
        type_word("crew")
        rows("search", [{"lobby", "crew"}])
        tap(746)
        rows("cleared", tagged)

        tap(578)
        check_panel("management")
        tap(width-38, 112)
        time.sleep(.75)
        check_panel("confirm")
        assert new_id in labels() and new_id in assignments()[0]
        tap(width-90, 112)
        wait_for(lambda: new_id not in labels())
        assert all(new_id not in ids for ids in assignments())
        send("Control_L+z")
        wait_for(lambda: new_id in labels())
        rows("undo", tagged)
        send("Control_L+Shift_L+z")
        wait_for(lambda: new_id not in labels())
        rows("redo", original)
        send("Control_L+z")
        wait_for(lambda: new_id in labels())
        rows("restored", tagged)

    # Reopen without passing a file. This reads the persisted session.
    with operator(binary, folder) as desk:
        rows("reopened", tagged)
        assert labels()[new_id] == dict(name="crew", color="#49ddad")
        assert assignments() == [["lobby", new_id], ["team"], ["lobby", "team"]]
        snapshot = before_saved(state)
        assert all(s["data"]["quickAccess"]["number"] == "042" for s in snapshot["shows"])
        tags = snapshot["interchange_data"]["manifest"]["tags"]
        assert tags["media"] == {"team": {"name": "Media only"}}
    assert project.read_bytes() == source
    print("Verified desktop tag editing, filtering, undo, redo and autosave recovery")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        exercise(Path(sys.argv[2]).resolve(), Path(folder))
