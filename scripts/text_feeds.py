"""Native GPUI and GTK file selection test. Run only on disposable Xvfb (1366x850 or 1600x900).

Use /usr/bin/python3 scripts/text_feeds.py OUTPUT_DIR target/debug/freeshow-gpui.
Requires the normal desktop test dependencies plus python3-gi, GTK 3 and dbus-daemon.
The portal runs on a private bus. Only the temporary notice file may be selected.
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
from PIL import Image
from selection import click
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x, item


# GTK is deliberately kept on its own main thread, separate from the portal.
SELECT = """
import gi
import sys
from pathlib import Path
gi.require_version('Gtk', '3.0')
from gi.repository import GLib, Gtk

file = Path(sys.argv[1])
dialog = Gtk.FileChooserDialog(title="Select test notice", action=Gtk.FileChooserAction.OPEN)
dialog.add_button("Open", Gtk.ResponseType.ACCEPT)
dialog.set_local_only(True)
dialog.set_current_folder(str(file.parent))
dialog.select_filename(str(file))

def accept():
    if dialog.get_filename() == str(file):
        dialog.response(Gtk.ResponseType.ACCEPT)
        return False
    dialog.select_filename(str(file))
    return True

GLib.timeout_add(450, accept)
GLib.timeout_add_seconds(12, lambda: dialog.response(Gtk.ResponseType.CANCEL))
assert dialog.run() == Gtk.ResponseType.ACCEPT and dialog.get_filename() == str(file)
dialog.destroy()
"""


@contextmanager
def picker(files, label="Review local text file"):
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
                assert opts["accept_label"] == label
                assert not opts.get("directory") and not opts.get("multiple")
                key = sender[1:].replace(".", "_")
                token = opts["handle_token"]
                response = f"/org/freedesktop/portal/desktop/request/{key}/{token}"
                file = files[len(chosen)]
                reply.return_value(GLib.Variant("(o)", (response,)))

                def answer():
                    env = dict(os.environ, HOME=str(file.parent), GTK_USE_PORTAL="0",
                               GSETTINGS_BACKEND="memory", DBUS_SESSION_BUS_ADDRESS=address,
                               XDG_CONFIG_HOME=str(file.parent / "gtk"),
                               XDG_DATA_HOME=str(file.parent / "gtk-data"))
                    subprocess.run([sys.executable, "-c", SELECT, str(file)], env=env,
                                   check=True, timeout=18)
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
    path = folder / "Venue.show"
    items = [
        item("VENUE UPDATE", "#77dbc4", 50, (130, 90, 1660, 120)),
        item("{txt_notice#1?Welcome}", "#ffffff", 128, (100, 300, 1720, 240)),
        item("{txt_notice#2?Check back soon}", "#ffe180", 86, (100, 565, 1720, 180)),
        item("{txt_notice#6?Main Hall}", "#a9bfd1", 50, (100, 875, 1720, 110)),
    ]
    slides = dict(a=dict(group="Notices", items=items, settings=dict(color="#102538")))
    show = dict(name="Venue notices", slides=slides, settings=dict(activeLayout="main"),
                layouts=dict(main=dict(name="Main", slides=[dict(id="a", transition=dict(type="none"))])))
    path.write_text(json.dumps(["notices", show]), encoding="utf8")
    return path


def read(pic):
    cropped = OUT / "feeds-verify.png"
    pic.resize((pic.width * 2, pic.height * 2)).save(cropped)
    text = subprocess.check_output(
        ["tesseract", str(cropped), "stdout", "--psm", "6"], text=True).lower()
    return " ".join(text.split())


def montage(review, private, published, live):
    width, gap = 760, 8
    height = width * 9 // 16
    result = Image.new("RGB", (2 * width + gap, 2 * height + gap), "#080c10")
    for i, pic in enumerate((review, private, published, live)):
        result.paste(pic.resize((width, height)), ((i % 2) * (width + gap), (i // 2) * (height + gap)))
    result.save(OUT / "text-feeds.jpg", quality=94, subsampling=0)


def run(binary, folder):
    project = make_show(folder)
    notice = folder / "Venue notices.txt"
    notice.write_text("Morning session\nDoors open", encoding="utf8")
    with picker([notice]) as (address, chosen), (OUT / "feeds.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   DBUS_SESSION_BUS_ADDRESS=address, FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def find(title, *, closing=False):
                def inspect():
                    try:
                        win = window(title)
                    except subprocess.CalledProcessError:
                        # A window decoration may disappear as xwininfo walks
                        # the tree. Require a successful probe in either case.
                        return None
                    return not win if closing else win

                return wait_for(inspect)

            desk = find("FreeShow GPUI - Frame ready")
            wait_for(lambda: (folder / "FreeShow-GPUI/session.json").exists())
            time.sleep(1.8)

            def focus():
                x.XSetInputFocus(display, int(desk, 16), 2, 0)
                x.XFlush(display)
                time.sleep(.25)

            focus()
            send("Home")
            send("5")
            time.sleep(1)
            start = grab(desk, "feeds-settings")
            assert start.size in {(1248, 748), (1260, 760)}, start.size
            dy = start.height - 760

            def control(px, py):
                click(desk, (px, py + dy))

            def panel(name):
                shot = grab(desk, "feeds-" + name)
                return shot.crop((244, 80 + dy, shot.width - 244, 507 + dy))

            def button(name, px, row, pink=False, press=True):
                # A long note or a different font can push the row down.
                # Find its actual vertical span by sampling the button fill.
                color = (115, 49, 89) if pink else (52, 57, 73)

                def visible():
                    pic = panel(name)
                    # Avoid clicking the transient Waiting for source / Cancel
                    # row while the asynchronous file picker resolves.
                    ys = [y for y in range(row - 80 - 42, row - 80 + 42)
                          if pic.getpixel((px - 244, y)) == color]
                    return (min(ys) + max(ys)) // 2 if len(ys) >= 10 else None

                py = wait_for(visible) + 80
                if press:
                    control(px, py)
                else:
                    return panel(name)

            def audience(name, changed_from=None, then_replace=False):
                send("Control_L+o")
                target = find("FreeShow • Output")

                def painted():
                    pic = grab(target, "feeds-" + name)
                    if pic.getpixel((10, 10)) != (16, 37, 56):
                        return None
                    if changed_from and pic.tobytes() == changed_from.tobytes():
                        return None
                    return pic

                pic = wait_for(painted)
                if then_replace:
                    verify(pic, "afternoon session garden entrance main hall")
                    name = "replacement"
                    changed_from = pic
                    # Save by atomic rename, as a text editor might do.
                    pending = notice.with_suffix(".tmp")
                    pending.write_text("Evening session\nWest entrance", encoding="utf8")
                    pending.replace(notice)
                    pic = wait_for(painted)
                focus()
                send("Control_L+o")
                find("FreeShow • Output", closing=True)
                time.sleep(.35)
                return pic

            def verify(pic, *expected):
                text = read(pic)
                print("Recognized", text, flush=True)
                for line in expected:
                    assert line in text, (line, text)

            def same_output(name, expected):
                actual = audience(name)
                assert actual.tobytes() == expected.tobytes(), name

            fallback = audience("fallback")
            verify(fallback, "welcome check back soon main hall")
            control(630, 333)  # Text and RSS feeds
            button("empty", 271, 148, pink=True)  # Add source
            control(410, 180)
            for char in "notice":
                send(char)
            assert not chosen
            control(300, 296)  # Choose .txt
            wait_for(lambda: chosen == [notice])
            focus()
            button("confirm", 266, 269)  # Read preview
            review = button("review", 271, 227, pink=True, press=False)
            verify(review, "morning session", "doors open")
            same_output("private", fallback)
            button("publish", 271, 227, pink=True)
            published = audience("published")
            verify(published, "morning session doors open main hall")

            # Refresh is private too. Cancel leaves the previous value live.
            notice.write_text("Afternoon session\nGarden entrance", encoding="utf8")
            button("manual", 403, 369)  # Review refresh
            button("read", 266, 269)
            revised = button("revised", 271, 227, pink=True, press=False)
            verify(revised, "afternoon session", "garden entrance")
            same_output("unconfirmed", published)
            button("cancel", 376, 227)
            same_output("cancelled", published)

            button("enable", 514, 369)  # Auto refresh
            button("interval", 266, 227)  # Every 3 s
            # Leave the audience window open across the timer boundary. No
            # navigation or project edits may be needed to update live text.
            current = audience("automatic", changed_from=published, then_replace=True)
            verify(current, "evening session west entrance main hall")
            active = panel("active")
            send("l")
            time.sleep(.5)
            verify(panel("locked"), "unlock output")
            notice.write_text("Unreviewed change\nDo not display", encoding="utf8")
            send("l")
            time.sleep(4.5)
            same_output("stopped", current)
            verify(panel("stopped-list"), "manual")
            button("remove", 626, 369)
            button("forget", 266, 209)
            same_output("restored", fallback)
            assert chosen == [notice]
            close_window(desk)
            assert app.wait(timeout=15) == 0
            session = (folder / "FreeShow-GPUI/session.json").read_text(encoding="utf8")
            assert all(value not in session for value in
                       (str(notice), "Morning session", "Afternoon session", "Evening session",
                        "Unreviewed change"))
            montage(review, fallback, active, current)
            print("Verified private review, publish, indexed rows, fallback, automatic refresh, "
                  "lock, removal and session privacy", flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[2]).resolve(), Path(tmp))
