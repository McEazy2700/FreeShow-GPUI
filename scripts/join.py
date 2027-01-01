"""Exercise the real native participant on an isolated Xvfb display.

Run /usr/bin/python3 scripts/join.py OUTPUT_DIR target/debug/freeshow-gpui.
Only the synthetic host below listens, on an ephemeral IPv4 loopback port.
No imported invitations, credentials, network discovery, or LAN devices.
"""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time

from PIL import Image
from selection import click, fixture
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x, xt


LOCAL = "127.0.0.1"
QUESTIONS = [
    dict(question="Where should we meet?", type="multi_choice", inputType="buttons",
         options=[dict(value=v) for v in ("Main hall", "Garden", "Workshop")]),
    dict(question="Which workshops interest you?", type="multi_choice", inputType="checkbox",
         options=[dict(value=v) for v in ("Photography", "Painting", "Drawing")]),
    dict(question="How many seats do you need?", type="number", inputType="input", min=1, max=8),
    dict(question="Suggest a topic for the next workshop", type="text", inputType="input",
         allowMultiple=False),
]
ANSWERS = ["Garden", ["Photography", "Drawing"], 3, "lighting"]


def receive(conn, n):
    buf = bytearray()
    while len(buf) < n:
        block = conn.recv(n - len(buf))
        assert block, "Participant disconnected mid-frame"
        buf.extend(block)
    return bytes(buf)


class Host:
    """Independent implementation of the bounded, one-request FS1 wire protocol."""
    def __init__(self):
        self.session = secrets.token_hex(16)
        self.participant = None
        self.index = -1
        self.answers = []
        self.connections = 0
        self.polls = 0
        self.failure = None
        self.stop = threading.Event()
        self.delay_poll = threading.Event()
        self.poll_held = threading.Event()
        self.poll_released = threading.Event()
        self.deferred = None

    def handle(self, conn):
        length = int.from_bytes(receive(conn, 4), "big")
        assert 1 <= length <= 16 * 1024
        packet = json.loads(receive(conn, length))
        assert set(packet) == {"request", "session", "participant"}
        assert packet["session"] == self.session, "Incorrect session"
        assert re.fullmatch("[0-9a-f]{32}", packet["participant"])
        req = packet["request"]
        index = self.index
        # The displayed question slot, input index and round are deliberately
        # different. Stale or position-based submissions must fail.
        epoch = 101 + index * 2
        if self.participant is None:
            assert req == {"Join": "alex"}, "Expected one Join with the synthetic name"
            self.participant = packet["participant"]
            assert self.participant != self.session
        else:
            assert packet["participant"] == self.participant, "Participant changed"
            if req == "Poll":
                self.polls += 1
            else:
                assert 0 <= index == len(self.answers) < len(QUESTIONS), "Duplicate answer"
                assert req == {"Answer": [epoch, {"index": index, "value": ANSWERS[index]}]}, req
                if index == 2:
                    assert type(req["Answer"][1]["value"]) in (int, float)
                self.answers.append(index)
        inputs = []
        if index >= 0:
            answered = len(self.answers) > index
            inputs.append(dict(QUESTIONS[index], index=index, answered=answered,
                               canAnswer=not answered))
        data = dict(name="Community workshops", joined=True, round=epoch, score=0,
                    inputCount=len(QUESTIONS), inputIndex=index, currentInputs=inputs,
                    closed=index < 0, time="", options=dict(requireName=True, randomNames=False,
                                                          allAtOnce=False, maxTime=0))
        payload = json.dumps({"Data": data}).encode()
        assert len(payload) <= 256 * 1024
        frame = len(payload).to_bytes(4, "big") + payload
        if req == "Poll" and self.delay_poll.is_set() and not self.poll_held.is_set():
            # Preserve the exact pre-submit snapshot and its TCP connection.
            # Listen for a second connection rather than completing the poll.
            assert index == 0 and not self.answers
            self.deferred = (conn.dup(), frame, time.monotonic())
            self.poll_held.set()
            return
        conn.sendall(frame)
        if self.deferred is not None:
            assert self.answers == [0], "Expected Submit during the pending poll"
            old, stale, began = self.deferred
            self.deferred = None
            with old:
                # Deliver the old, still-answerable question after the receipt
                # and before the client's three-second transport timeout.
                time.sleep(.25)
                assert time.monotonic() - began < 2.9, "Late poll missed its deadline"
                old.sendall(stale)
            self.poll_released.set()

    def serve(self, listener):
        try:
            while not self.stop.is_set():
                try:
                    conn, peer = listener.accept()
                except socket.timeout:
                    continue
                with conn:
                    self.connections += 1
                    assert peer[0] == LOCAL
                    conn.settimeout(2)
                    self.handle(conn)
        except Exception as exc:
            self.failure = exc
        finally:
            if self.deferred is not None:
                self.deferred[0].close()

    def check(self):
        if self.failure:
            raise self.failure

    @contextmanager
    def listen(self):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
            sock.bind((LOCAL, 0))
            sock.settimeout(.2)
            sock.listen(4)
            self.address = f"{LOCAL}:{sock.getsockname()[1]}"
            self.invite = f"FS1-{self.address}/{self.session}"
            worker = threading.Thread(target=self.serve, args=(sock,), daemon=True)
            worker.start()
            try:
                yield self
            finally:
                self.stop.set()
                worker.join(timeout=4)
                assert not worker.is_alive()
                self.check()


def paste(invitation):
    # A separate GTK process owns the clipboard on this private display only.
    # Send the temporary invitation via stdin, never the process arguments.
    program = """
import gi, sys
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
clipboard.set_text(sys.stdin.readline().strip(), -1)
GLib.timeout_add_seconds(12, Gtk.main_quit)
print("ready", flush=True)
Gtk.main()
"""
    with subprocess.Popen([sys.executable, "-c", program], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as owner:
        try:
            owner.stdin.write(invitation + "\n")
            owner.stdin.flush()
            assert owner.stdout.readline().strip() == "ready"
            send("Control_L+v")
            time.sleep(.65)
        finally:
            owner.terminate()
            owner.wait(timeout=5)


def recognize(pic):
    image = OUT / "join-verify.png"
    pic.resize((pic.width * 2, pic.height * 2)).save(image)
    text = subprocess.check_output(["tesseract", str(image), "stdout", "--psm", "6"],
                                   text=True).lower()
    return " ".join(text.split())


def buttons(pic):
    # Find full-width button fills above or below the text. Labels and their
    # widths depend on installed fonts. Exclude the header's back button.
    colors = {(52, 57, 73), (146, 37, 97), (47, 47, 56), (61, 61, 70)}
    pixels = pic.load()
    rows = []
    for y in range(44, pic.height):
        spans = []
        start = None
        for x in range(pic.width):
            if pixels[x, y] in colors:
                if start is None:
                    start = x
            elif start is not None:
                if x - start >= 32:
                    spans.append((start, x))
                start = None
        if not spans:
            continue
        if not rows or y - rows[-1][0] >= 34:
            rows.append((y, 0, []))
        total = sum(end - start for start, end in spans)
        if total > rows[-1][1]:
            top = rows[-1][0]
            rows[-1] = (top, total, [((x1 + x2) // 2, top + 14) for x1, x2 in spans])
    return [controls for _, _, controls in rows]


def montage(pictures):
    w, h = pictures[0].size
    joined = Image.new("RGB", (2 * w + 8, 2 * h + 8), "#080c10")
    for i, panel in enumerate(pictures):
        joined.paste(panel, ((w + 8) * (i % 2), (h + 8) * (i // 2)))
    joined.save(OUT / "join.jpg", quality=94, subsampling=0)


def run(binary, root):
    project = root / "workshops.fsproject"
    fixture(project)
    with Host().listen() as host, (OUT / "join.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(root), XDG_CONFIG_HOME=str(root / "config"),
                   FREESHOW_FRAME_PROBE="1", LP_NUM_THREADS="2")
        app = subprocess.Popen([binary, project], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            def ready():
                try:
                    return window("FreeShow GPUI - Frame ready")
                except subprocess.CalledProcessError:
                    return None

            desk = wait_for(ready)
            wait_for(lambda: (root / "FreeShow-GPUI/session.json").exists())
            time.sleep(1.5)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("5")
            time.sleep(1)
            start = grab(desk, "join-settings")
            assert start.size in {(1248, 748), (1260, 760)}, start.size
            dy = start.height - 760
            left = 244 + start.width - 1260

            def panel(name):
                host.check()
                shot = grab(desk, "join-" + name)
                return shot.crop((left, 80 + dy, left + 772, 380 + dy))

            def press(px, py):
                click(desk, (px, py + dy))
                # Hover paint masks both the selected color and the normal
                # fill. Park the pointer on the empty panel area after a click.
                xt.XTestFakeMotionEvent(display, 0, 700, 520, 0)
                x.XFlush(display)
                time.sleep(.2)

            def evidence(name, pattern, *, menu=False, expected_y=None):
                def painted():
                    pic = panel(name)
                    rows = buttons(pic)
                    # Empty project menus also contain the Copy field toolbar.
                    if menu:
                        rows = [row for row in rows if row[0][1] < 90]
                    if [len(row) for row in rows] == pattern:
                        if expected_y is None or abs(rows[0][0][1] - expected_y) <= 20:
                            return pic, rows

                return wait_for(painted)

            def hit(point):
                press(point[0] + left, point[1] + 80)

            # Enter through Settings. The Xvfb clipboard contains a new
            # synthetic invitation that only this test's host will accept.
            press(630, 371)
            _, menu = evidence("menu", [2], menu=True)
            hit(menu[0][1])  # Join on LAN
            _, form = evidence("login", [2], expected_y=186)
            check = form[0][0]
            press(388, check[1] + 80 - 84)
            paste(host.invite)
            press(385, check[1] + 80 - 42)
            for key in "alex":
                send(key)
            hit(check)  # Check host
            consent, checked = evidence("consent", [2], expected_y=146)
            text = recognize(consent)
            print("Host check", text)
            assert "alex" in text and "unencrypted" in text, text
            assert host.session not in text
            assert host.connections == 0, "Connected before consent"
            hit(checked[0][0])  # Connect
            wait_for(lambda: host.participant)
            wait_for(lambda: host.polls > 0)
            waiting, _ = evidence("waiting", [1])
            assert "waiting" in recognize(waiting)

            pictures = [consent]
            for i, answer in enumerate(ANSWERS):
                host.index = i
                shape = [1, 3, 1] if i < 2 else [1, 1]
                _, rows = evidence(f"question-{i}", shape)
                submit = rows[-1][0]
                if i == 0:
                    hit(rows[1][1])
                elif i == 1:
                    # Click out of order. The wire value follows option order.
                    hit(rows[1][2])
                    hit(rows[1][0])
                else:
                    hit((submit[0], submit[1] - 42))
                    for key in str(answer):
                        send(key)

                if i < 2:
                    click(desk, (660, 410))
                    time.sleep(.45)
                    pictures.append(panel(f"answer-{i}"))
                else:
                    panel(f"answer-{i}")
                assert len(host.answers) == i, "Sent input before Submit"
                if i == 0:
                    host.delay_poll.set()
                    assert host.poll_held.wait(8), "Client did not poll before Submit"
                hit(submit)  # Exactly one click, including during the held poll.
                if i == 0:
                    assert host.poll_released.wait(3), "Submit was blocked by a poll"
                    host.check()
                    time.sleep(.3)
                previous = host.polls

                def settled():
                    host.check()
                    return len(host.answers) > i or host.polls >= previous + 2

                wait_for(settled)
                assert len(host.answers) == i + 1, "Single Submit failed to transmit"
                receipt, remaining = evidence(f"receipt-{i}", [1])
                assert host.answers == list(range(i + 1)), "Missing answer"
                text = recognize(receipt)
                assert "response received" in text, text
                print("Server verified", QUESTIONS[i]["inputType"], answer, flush=True)
            pictures.append(receipt)
            hit(remaining[0][0])  # Leave
            evidence("left", [2], menu=True)
            count = host.connections
            time.sleep(2.5)
            host.check()
            assert host.connections == count, "Participant continued polling after Leave"
            close_window(desk)
            assert app.wait(timeout=15) == 0
            for path in (root / "FreeShow-GPUI").rglob("*.json"):
                session = path.read_text(encoding="utf8")
                assert host.session not in session and host.participant not in session
                assert "Community workshops" not in session
            montage(pictures)
            print("Verified consent, join, one-click answers, late poll, receipts and disconnect",
                  flush=True)
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(sys.argv[2]).resolve(), Path(directory))
