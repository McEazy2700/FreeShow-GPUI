"""Rehearse the packaged executable on a disposable GitHub-hosted Windows runner.

Only post keys to our own operator HWND. PrintWindow never captures the desktop.
Use the preset created in the startup probe and restore its bindings on exit.
"""
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import time

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "windows-rehearsal"
CASES = [
    ("gather", (9, 47, 50), [1, 2, 3], 3),
    ("stories", (243, 235, 217), [1, 2, 3], 2),
    ("response", (36, 25, 64), [1, 2, 3, 1], 3),
    ("outing", (0, 0, 0), [1, 2, 3, 4, 3, 4, 7], 6),
]


def binding(dll, name, result, *args):
    function = getattr(dll, name)
    function.argtypes = args
    function.restype = result
    return function


def initialize():
    global owner, find, rect, paint, post, scan, create, bitmap, select, delete, close
    u, g = c.windll.user32, c.windll.gdi32
    p, h = c.c_void_p, w.HANDLE
    owner = binding(u, 'GetWindowThreadProcessId', w.DWORD, h, p)
    find = binding(u, 'FindWindowExW', h, h, h, w.LPCWSTR, w.LPCWSTR)
    rect = binding(u, 'GetClientRect', w.BOOL, h, p)
    paint = binding(u, 'PrintWindow', w.BOOL, h, h, w.UINT)
    post = binding(u, 'PostMessageW', w.BOOL, h, w.UINT, w.WPARAM, w.LPARAM)
    scan = binding(u, 'MapVirtualKeyW', w.UINT, w.UINT, w.UINT)
    create = binding(g, 'CreateCompatibleDC', h, h)
    bitmap = binding(g, 'CreateDIBSection', h, h, p, w.UINT, p, h, w.DWORD)
    select = binding(g, 'SelectObject', h, h, h)
    delete = binding(g, 'DeleteObject', w.BOOL, h)
    close = binding(g, 'DeleteDC', w.BOOL, h)
    u.SetProcessDPIAware()


def owned(app, hwnd):
    pid = w.DWORD()
    return app.poll() is None and owner(hwnd, c.byref(pid)) and pid.value == app.pid


def window(app, title):
    hwnd = None
    while (hwnd := find(None, hwnd, None, title)):
        if owned(app, hwnd):
            return hwnd


def wait(app, label, predicate):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise RuntimeError(f"App exited during {label} ({app.returncode})")
        value = predicate()
        if value:
            return value
        time.sleep(.15)
    raise RuntimeError(f"Timed out waiting for {label}")


def frame(app, hwnd):
    bounds = w.RECT()
    if not owned(app, hwnd) or not rect(hwnd, c.byref(bounds)):
        raise RuntimeError("Output closed")
    width, height = bounds.right, bounds.bottom
    if not (160 <= width <= 4096 and 90 <= height <= 2160):
        raise RuntimeError(f"Unexpected client size {width} x {height}")
    # Top-down, uncompressed 32-bit BITMAPINFOHEADER.
    info = (c.c_int32 * 10)(40, width, -height, 1 | (32 << 16))
    data = c.c_void_p()
    dc = create(None)
    surface = bitmap(dc, c.byref(info), 0, c.byref(data), None, 0)
    previous = select(dc, surface)
    try:
        if not (dc and surface and previous and data and paint(hwnd, dc, 3)):
            raise RuntimeError("Window capture unavailable")
        pixels = c.string_at(data, width * height * 4)
        return Image.frombytes("RGB", (width, height), pixels, "raw", "BGRX")
    finally:
        select(dc, previous)
        delete(surface)
        close(dc)


def key(app, desk, vk):
    flags = 1 | (scan(vk, 0) << 16)
    if vk in (0x24, 0x27):
        flags |= 1 << 24
    for message, state in ((0x100, flags), (0x101, flags | 0xC0000000)):
        if not owned(app, desk) or not post(desk, message, vk, state):
            raise RuntimeError(f"Operator rejected key {vk}")
    time.sleep(.2)


def visible(shot, background):
    w, h = shot.size
    # Ignore borders and letterboxing. Require the intended background
    # plus contrasting text, including dark lettering on the pale reading.
    area = shot.crop((w//10, h//5, 9*w//10, 4*h//5))
    delta = ImageChops.difference(area, Image.new("RGB", area.size, background))
    hist = delta.convert("L").histogram()
    return sum(hist[:4]) > .5*area.width*area.height and sum(hist[120:]) > 80


def run(profile, name, background, links, last):
    source = ROOT / "tests" / "rehearsal" / (name + ".show")
    pristine = source.read_bytes()
    show = json.loads(pristine)[1]
    slides = show["layouts"][show["settings"]["activeLayout"]]["slides"]
    app = subprocess.Popen([ROOT / "FreeShow-GPUI.exe", source],
                           env=dict(os.environ, FREESHOW_FRAME_PROBE="1"))
    try:
        def get(title):
            return wait(app, title, lambda: window(app, title))

        desk = get("FreeShow GPUI - Frame ready")

        def imported():
            # Autosave publishes the initial service asynchronously. A clean
            # profile can have a keymap and still have no session file.
            try:
                session = json.loads((profile / "session.json").read_bytes())
            except (FileNotFoundError, PermissionError):
                return False
            return any(s["data"]["name"] == show["name"] for s in session["shows"])

        wait(app, name + " import", imported)
        time.sleep(.6)
        key(app, desk, 0x24)  # Home
        key(app, desk, 0x75)  # F6
        audience = get("FreeShow • Output")
        key(app, desk, 0x76)  # F7
        stage = get("FreeShow • Stage")
        frames = []
        for i, linked in enumerate(links, start=1):
            if i > 1:
                key(app, desk, 0x27)
            label = f"{name}-{i}"
            time.sleep(.55)
            def settled():
                shot = frame(app, audience)
                if not visible(shot, background):
                    return
                if frames and frames[-1] == shot.tobytes():
                    return
                time.sleep(.16)
                if shot.tobytes() == frame(app, audience).tobytes():
                    return shot

            shot = wait(app, label, settled)
            shot.save(OUT / (label + ".png"))
            pixels = shot.tobytes()
            frames.append(pixels)
            if pixels != frames[linked-1] or frames.index(pixels) != linked-1:
                raise RuntimeError(f"Incorrect linked occurrence at {label}")
            # The stage is a separate swap chain. A ready audience frame
            # does not imply that the stage has presented its notes.
            def stage_note():
                notes = frame(app, stage)
                red, _, blue = notes.split()
                count = sum(ImageChops.subtract(red, blue).histogram()[61:])
                return (notes, count) if count >= 40 else None
            try:
                notes, count = wait(app, label + " stage notes", stage_note)
            except RuntimeError:
                diagnostic = frame(app, stage)
                diagnostic.save(OUT / (label + "-stage-failure.png"))
                red, _, blue = diagnostic.split()
                diff = ImageChops.subtract(red, blue)
                print(f"::error::Stage {label} {diagnostic.size} range {diagnostic.getextrema()} "
                      f"gold {sum(diff.histogram()[61:])} maximum {diff.getextrema()[1]}", flush=True)
                raise
            notes.save(OUT / (label + "-stage.png"))
            print(f"::notice::Verified {label} audience and stage pixels, {count} highlighted", flush=True)
        key(app, desk, 0x77)  # F8
        wait(app, name + " blackout", lambda: not frame(app, audience).getbbox())
        if not owned(app, desk) or not post(desk, 0x10, 0, 0):
            raise RuntimeError("Operator close failed")
        exit_code = app.wait(timeout=15)
        if exit_code or source.read_bytes() != pristine:
            raise RuntimeError(f"{name} changed or app exited abnormally ({exit_code})")
        saved = json.loads((profile / "selection.json").read_bytes())
        if saved["cue"] != last or saved["slide"] != slides[-1]["id"]:
            raise RuntimeError(f"Wrong final selection for {name}, got {saved['cue']} / {saved['slide']}, expected {last} / {slides[-1]['id']}")
        print(f"::notice::{name} verified blackout, clean exit, source integrity and last position", flush=True)
    finally:
        if app.poll() is None:
            app.kill()
            app.wait(timeout=10)


if __name__ == "__main__":
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Run only in disposable GitHub-hosted Windows CI")
    initialize()
    OUT.mkdir(exist_ok=True)
    profile = Path(os.environ["LOCALAPPDATA"]) / "FreeShow-GPUI"
    path = profile / "shortcuts.json"
    if not path.exists():
        # The isolated release rehearsal may run before a startup probe.
        probe = subprocess.Popen([ROOT / "FreeShow-GPUI.exe"],
                                 env=dict(os.environ, FREESHOW_FRAME_PROBE="1"))
        try:
            desk = wait(probe, "first launch", lambda: window(probe,"FreeShow GPUI - Frame ready"))
            time.sleep(.8)
            if not owned(probe, desk) or not post(desk, 0x10, 0, 0) or probe.wait(timeout=15):
                raise RuntimeError("Profile setup failed")
        finally:
            if probe.poll() is None:
                probe.kill()
                probe.wait(timeout=10)
    original = path.read_bytes()
    data = json.loads(original)
    for i, command in enumerate(("audience", "stage", "clear"), start=6):
        data["bindings"][command] = [dict(key=f"f{i}", primary=False, alt=False, shift=False)]
    try:
        path.write_text(json.dumps(data), encoding="utf8")
        for case in CASES:
            try:
                run(profile, *case)
            except Exception as error:
                print(f"::error::{case[0]} {type(error).__name__} {str(error)[:300]}", flush=True)
                raise
    finally:
        path.write_bytes(original)
    print("::notice::Packaged Windows executable passed 4 shows, 17 audience frames, "
          "stage note colors, linked repetitions, blackout and saved positions")
