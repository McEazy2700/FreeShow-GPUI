"""Real GPUI + GStreamer timed captions in a disposable Xvfb session.

Only the file portal is stubbed. Register it on a private D-Bus daemon used
solely by this test, never on the user's session. The production binary
must receive every command through normal mouse and keyboard events.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

from gi.repository import Gio, GLib
from desktop import count, fixture
from selection import click
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x


@contextmanager
def picker(files):
    with subprocess.Popen(["dbus-daemon", "--session", "--nofork", "--print-address=1"],
                          stdout=subprocess.PIPE, text=True) as daemon:
        try:
            address = daemon.stdout.readline().strip()
            assert address.startswith("unix:")
            flags = Gio.DBusConnectionFlags
            bus = Gio.DBusConnection.new_for_address_sync(
                address, flags.AUTHENTICATION_CLIENT | flags.MESSAGE_BUS_CONNECTION, None, None)
            name = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                                 "org.freedesktop.DBus", "RequestName",
                                 GLib.Variant("(su)", ("org.freedesktop.portal.Desktop", 4)),
                                 None, Gio.DBusCallFlags.NONE, 2000, None)
            assert name.unpack() == (1,)
            interface = Gio.DBusNodeInfo.new_for_xml("""
            <node><interface name="org.freedesktop.portal.FileChooser">
            <property name="version" type="u" access="read"/>
            <method name="OpenFile"><arg type="s" direction="in"/>
            <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
            <arg type="o" direction="out"/></method></interface></node>""")
            chosen = []

            def choose(conn, sender, path, iface, method, args, reply):
                _, title, opts = args.unpack()
                assert method == "OpenFile" and title == "Open File"
                assert opts["accept_label"] == "Review local SRT or WebVTT"
                assert not opts.get("directory") and not opts.get("multiple")
                key = sender[1:].replace(".", "_")
                token = opts["handle_token"]
                response = f"/org/freedesktop/portal/desktop/request/{key}/{token}"
                file = files[len(chosen)]
                reply.return_value(GLib.Variant("(o)", (response,)))

                def answer():
                    uris = GLib.Variant("as", [file.as_uri()])
                    conn.emit_signal(sender, response, "org.freedesktop.portal.Request",
                                     "Response", GLib.Variant("(ua{sv})", (0, {"uris": uris})))
                    chosen.append(file)
                    print("File chosen", file.name, flush=True)
                    return False

                GLib.timeout_add(60, answer)

            bus.register_object("/org/freedesktop/portal/desktop", interface.interfaces[0],
                                choose, lambda *_: GLib.Variant("u", 4), None)
            loop = GLib.MainLoop()
            thread = threading.Thread(target=loop.run, daemon=True)
            thread.start()
            try:
                yield address, chosen
            finally:
                loop.quit()
                thread.join(timeout=5)
                bus.close_sync(None)
        finally:
            daemon.terminate()
            daemon.wait(timeout=5)


def make_show(folder):
    path = folder / "Timed.show"
    fixture(path)
    key, show = json.loads(path.read_text())
    show["slides"]["a"]["items"].pop(0)
    show["slides"]["b"] = show["slides"]["a"]
    show["media"] = {}
    order = []
    for letter, base in (("a", "0x702020"), ("b", "0x602070")):
        media = folder / (letter + ".webm")
        # The silent synthetic video has a flashing rectangle and three
        # colored segments distinguishable at positions 0, 5 and 10 seconds.
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
                        f"color=c={base}:s=320x180:r=8:d=13", "-an", "-vf",
                        "drawbox=c=0x206020:t=fill:enable='gte(t,4.5)',"
                        "drawbox=c=0x202070:t=fill:enable='gte(t,9.5)',"
                        "drawbox=x=30:y=40:w=80:h=12:c=white:t=fill:enable='lt(mod(t,1),0.5)'",
                        "-c:v", "libvpx", "-g", "8", "-threads", "1", str(media)], check=True)
        show["media"][letter] = dict(path=str(media), muted=True, loop=False)
        order.append(dict(id=letter, background=letter, transition=dict(type="none")))
    show["layouts"]["main"]["slides"] = order
    path.write_text(json.dumps([key, show]), encoding="utf8")
    files = [folder / "Morning.srt", folder / "Evening.vtt"]
    for i, file in enumerate(files):
        cues = "WEBVTT\n\n" if i else ""
        dot = "." if i else ","
        for n, (a, b, line) in enumerate(((0, 4, "Welcome"), (4, 9, "Announcements"), (9, 20, "Closing"))):
            if i:
                line = ("Gathering", "Reading", "Farewell")[n]
            cues += f"{n+1}\n00:00:{a:02}{dot}000 --> 00:00:{b:02}{dot}000\n{line}\n\n"
        file.write_text(cues, encoding="utf8")
    return path, files


def run(binary, folder):
    path, files = make_show(folder)
    with picker(files) as (address, chosen), (OUT / "timed.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   DBUS_SESSION_BUS_ADDRESS=address, FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary, path], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())
            time.sleep(1.8)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Home")
            send("Control_L+9")
            # No file is chosen unless the operator clicks Choose file.
            # Each stage has its own background color generated above.
            red, purple, green, blue = (110, 29, 31), (94, 30, 111), (31, 93, 31), (30, 30, 110)

            def close_color(actual, expected):
                return max(abs(a - b) for a, b in zip(actual, expected)) < 10

            def preview(color):
                pic = grab(desk, "timed-video")
                return pic if close_color(pic.getpixel((pic.width - 32, 110)), color) else None

            start = wait_for(lambda: preview(red))
            assert start.size in {(1248, 748), (1260, 760)}, start.size
            dy = start.height - 760

            def control(px, py=608):
                click(desk, (px, py + dy))

            def focus():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.2)

            def show_output():
                send("Control_L+o")
                target = wait_for(lambda: window("FreeShow • Output"))
                focus()
                return target

            def hide_output():
                focus()
                send("Control_L+o")
                wait_for(lambda: not window("FreeShow • Output"))

            def sample(name, color, expected=None):
                def painted():
                    pic = grab(target, name)
                    if not close_color(pic.getpixel((20, 20)), color):
                        return None
                    yellow = count(pic)
                    if (expected and yellow > 400) or (not expected and not yellow):
                        return pic
                    return None

                pic = wait_for(painted)
                if expected:
                    label = OUT / (name + "-label.png")
                    # Isolate high-red glyphs from each dark video background
                    # to give OCR the same contrast across all three segments.
                    area = pic.crop((0, int(pic.height * .7), pic.width, pic.height))
                    area.getchannel("R").point(lambda v: 0 if v > 155 else 255).save(label)
                    text = subprocess.check_output(
                        ["tesseract", str(label), "stdout", "--psm", "7"], text=True)
                    assert expected.lower() in text.lower(), (expected, text)
                print(name, expected or "clear", flush=True)
                return pic

            def load(index):
                control(300, 490 if index == 0 else 517)
                wait_for(lambda: len(chosen) == index + 1)

                def ready():
                    frame = grab(desk, f"timed-review-{index}")
                    return frame.getpixel((650, 690 + dy)) == (34, 96, 76)

                wait_for(ready)
                # Click only after the new cue list replaces the previous one.
                time.sleep(.4)

            def start_track():
                control(730, 700)
                send("Control_L+9")
                time.sleep(.6)
                return show_output()

            control(177)  # Pause
            control(215)  # −5 s, clamped at zero
            send("Control_L+0")
            time.sleep(.5)
            control(148, 602)
            time.sleep(.6)
            load(0)
            target = show_output()
            sample("timed-srt-private", red)
            hide_output()
            target = start_track()
            first = sample("timed-srt-start", red, "Welcome")
            # Wait beyond cue 1's end in wall time. Paused video and text
            # must both remain unchanged until the playhead actually moves.
            time.sleep(4.2)
            assert grab(target, "timed-paused").tobytes() == first.tobytes()
            control(328)  # +5 s
            sample("timed-srt-seek", green, "Announcements")
            control(215)  # −5 s
            rewound = sample("timed-srt-rewind", red, "Welcome")
            # Ignore only perimeter sampling at the scaled video boundary.
            # The whole caption box and flashing marker must be identical.
            inside = (2, 2, first.width - 2, first.height - 2)
            assert rewound.crop(inside).tobytes() == first.crop(inside).tobytes()
            # Take another clip, also containing a captions item and at a
            # position covered by the prior cue. No stale text may follow it.
            focus()
            send("Right")
            sample("timed-replaced", purple)
            control(177)
            control(215)
            sample("timed-replaced-paused", purple)
            hide_output()
            send("Control_L+9")
            time.sleep(.6)
            load(1)
            target = start_track()
            sample("timed-vtt-start", purple, "Gathering")
            control(328)
            sample("timed-vtt-seek", green, "Reading")
            control(328)
            sample("timed-vtt-last", blue, "Farewell")
            # The final cue runs to 20 s, well past the 13 s video duration.
            # It must disappear because of EOS, even on the retained frame.
            control(177)
            sample("timed-vtt-ended", blue)
            control(177)
            sample("timed-vtt-restarted", purple)
            assert chosen == files
            print("Real decoder pause, seeks, replacement, EOS and replay passed", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
