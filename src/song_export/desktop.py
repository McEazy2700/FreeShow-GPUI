"""Native save-menu regression. Use a disposable 1600×900 Xvfb session.

The private D-Bus daemon responds to SaveFile only. The production GPUI app
receives all commands through real window events. Never use a normal desktop.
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

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from selection import click
from startup import close_window
from visual import OUT, display, grab, wait_for, window, x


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
            <method name="SaveFile"><arg type="s" direction="in"/>
            <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
            <arg type="o" direction="out"/></method></interface></node>""")
            chosen = []

            def choose(conn, sender, path, iface, method, args, reply):
                _, title, opts = args.unpack()
                assert method == "SaveFile" and title == "Save File"
                assert opts["current_name"] == files[len(chosen)].name, opts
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


def sample(folder, binary):
    show = folder / "Fixture.show"
    line = dict(text=[dict(value="🌍 Line")], chords=[dict(pos=3, key="X")])
    slides = dict(
        a=dict(group="Verse 1", notes="PRIVATE notes", items=[dict(lines=[line])]),
        b=dict(group="Chorus", items=[dict(lines=[dict(text=[dict(value="PRIVATE disabled")])])]),
    )
    order = [dict(id="a"), dict(id="b", disabled=True)]
    obj = dict(name="Fixture", slides=slides, settings=dict(activeLayout="main"),
               layouts=dict(main=dict(name="Main", slides=order)))
    show.write_text(json.dumps(["key", obj]), encoding="utf-8")
    files = [folder / p for p in ["Fixture.txt", "Fixture - chords.txt", "Fixture.cho", "Fixture.xml"]]
    with picker(files) as (address, chosen), (OUT / "song.log").open("wb") as logfile:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   DBUS_SESSION_BUS_ADDRESS=address, FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary, show], env=env, stdout=logfile, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())
            time.sleep(1.5)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            for i, dest in enumerate(files):
                click(desk, (13, 5))
                time.sleep(.3)
                grip = grab(desk, "song-menu")
                assert grip.size in {(1260, 760), (1248, 748)}, grip.size
                dy = grip.height - 760
                click(desk, (95, 281 + dy))
                time.sleep(.4)
                grab(desk, "song-format")
                click(desk, (106, 71 + i * 30 + dy))
                wait_for(dest.is_file)
                data = dest.read_text(encoding="utf-8")
                print(dest.name, len(data), flush=True)
                assert "PRIVATE" not in data and "🌍" in data
                if i == 0:
                    assert "[X]" not in data
                if i in [1, 2]:
                    assert "🌍 [X]Line" in data
                if i == 3:
                    assert ".   X" in data
                (OUT / dest.name).write_text(data, encoding="utf-8")
            assert chosen == files
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        sample(Path(tmp), Path(sys.argv[2]).resolve())
