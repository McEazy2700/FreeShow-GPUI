"""Explicit stage-view approval in two native GPUI processes, private Xvfb only.

Run /usr/bin/python3 src/stage/follow.py OUTPUT_DIR target/debug/freeshow-gpui.
Only the temporary host and guest profiles are used. IPv4 loopback only.
"""
from contextlib import ExitStack
from pathlib import Path
import sys
import tempfile
import time

from paired import badge, board, button, clipboard_check, front, keyboard, operator, windows
from poll import words
from selection import click
from visual import grab, send, wait_for


def layout():
    def box(kind, top, height, size, color, label="", visible=True):
        return dict(kind=kind, rect=[65, top, 1790, height], size=size, bold=True, fg=color,
                    align="center", visible=visible, label=label)

    def heading(left, label, color):
        return {**box("Label", 35, 100, 64, color, label), "rect": [left, 35, 900, 100]}

    def slide(kind, left, panel):
        # The bright green is a sentinel for an incorrect plain text fallback.
        return {**box(kind, 160, 506, 96, 0x40ff44), "rect": [left, 160, 900, 506],
                "options": dict(keep_style=True, panel=panel)}

    return dict(name="Confidence", background=0x122941, items=[
        heading(40, "ON STAGE", 0x70e6a0), heading(980, "UP NEXT", 0xb4cdf6),
        slide("Current", 40, 0x0a1727), slide("Next", 980, 0x1f3857),
        box("Notes", 695, 160, 94, 0xffdc88),
        box("Chat", 875, 165, 86, 0xfa8bda),
        box("Label", 818, 180, 80, 0x40ff44, "/tmp/fixture-private-path"),
        box("Label", 818, 180, 80, 0x40ff44, "Hidden fixture", False),
    ])


def confirm(host, scene, name, current, upcoming):
    last = []
    def painted():
        pic = grab(scene, "follow-" + name)
        if pic.getpixel((10, 10)) != (18, 41, 65):
            return False
        colors = dict((value, count) for count, value in pic.getcolors(2**20))
        assert colors.get((64, 255, 68), 0) == 0, "Hidden content or fallback text"
        if colors.get((255, 220, 136), 0) < 50:
            return False

        def field(rect):
            scale = pic.width / 1920
            crop = pic.crop(tuple(round(x * scale) for x in rect))
            return words(crop.resize((crop.width * 2, crop.height * 2)))

        last[:] = [field((40, 245, 940, 580)), field((980, 245, 1880, 580)),
                   field((65, 700, 1855, 850))]
        if last != [current.replace(" ", ""), upcoming.replace(" ", ""), "forthestageonly"]:
            return False
        # Same desktop, geometry, and font library. Both full thumbnails must be
        # identical, including glyph position, scale, color and stage panels.
        original = grab(host, "follow-source-" + name)
        assert original.size == pic.size
        region = (0, 0, pic.width, int(670 * pic.width / 1920))
        return original.crop(region).tobytes() == pic.crop(region).tobytes()

    try:
        wait_for(painted)
    except RuntimeError as exc:
        raise AssertionError(f"Guest thumbnails differed from native host stage: {last}") from exc
    print("Verified identical stage thumbnails", name, current, upcoming, flush=True)


def run(root, binary):
    with ExitStack() as stack:
        host, preview = stack.enter_context(operator(root, binary, "follow-host", layout()))
        click(host, button(host, "stagelink", "follow-setup"))
        start = button(host, "hostonlan", "follow-host")
        click(host, (start[0] + 130, start[1]))
        keyboard("127.0.0.1")
        send("Control_L+a")
        send("Control_L+c")
        clipboard_check("ip")
        click(host, start)
        click(host, button(host, "copyinvitation", "follow-invite"))
        clipboard_check("invite")
        peer, screen = stack.enter_context(operator(root, binary, "follow-peer"))
        send("Control_L+o")
        audience = next(iter(wait_for(lambda: windows("FreeShow • Output"))))
        time.sleep(1)
        original = grab(audience, "follow-audience")
        front(peer)
        click(peer, button(peer, "stagelink", "follow-peer-off"))
        check = button(peer, "checkinvitation", "follow-check")
        click(peer, (check[0] - 190, check[1]))
        send("Control_L+v")
        time.sleep(.55)
        click(peer, check)
        click(peer, button(peer, "connect", "follow-connect"))
        button(peer, "sendtopeer", "follow-linked", True)
        board(screen, "follow-chat-only", [])
        front(host)
        click(host, button(host, "sharelayout", "follow-offer"))
        offer = button(host, "offerwithnotes", "follow-review")
        board(screen, "follow-review-private", [])
        click(host, offer)
        front(peer)
        watch = button(peer, "viewstage", "follow-preview")
        board(screen, "follow-not-yet", [])
        click(peer, watch)
        confirm(preview, screen, "first", "welcome", "take a seat")
        assert grab(audience, "follow-audience-after").tobytes() == original.tobytes()
        front(host)
        offset = grab(host, "follow-host-active").height - 760
        click(host, (445, 53 + offset))
        badge(host, "follow-on-show")
        send("Right")
        confirm(preview, screen, "second", "take a seat", "our community")
        front(peer)
        click(peer, button(peer, "stopviewing", "follow-stop", stop=True))
        board(screen, "follow-local-again", [])
        button(peer, "sendtopeer", "follow-chat-remains", True)
        assert grab(audience, "follow-audience-end").tobytes() == original.tobytes()
        front(host)
        click(host, badge(host, "follow-quit"))
        print("Verified chat-only start, bilateral consent, live cues, audience isolation and stop",
              flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp), Path(sys.argv[2]).resolve())
