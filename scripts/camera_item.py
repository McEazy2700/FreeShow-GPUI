"""Test camera boxes on a real GPUI audience window without opening a camera.

Use a dedicated Xvfb display. Pass a Rust test executable as the second
argument, or omit it to let Cargo build and run the test.
"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from visual import OUT, grab, window


TEST = "live::boxes::tests::camera_pixels"
BACKGROUND = (17, 23, 34)
EMPTY = (36, 48, 70)
GREEN = (50, 204, 42)
BLUE = (33, 130, 244)


def expected(live):
    # Boundaries and gaps never receive video. Positions are 1920 x 1080.
    for x in (36, 900, 1020, 1900):
        for y in (40, 190, 450, 540, 660, 920, 1040):
            yield x, y, BACKGROUND
    for x in (120, 340, 580, 810):
        for y in (135, 290, 450):
            # Normal contain, then a legacy camera with a 50% left crop.
            yield x, y, (GREEN if x < 460 else BLUE) if live else EMPTY
            yield x + 1000, y, BLUE if live else EMPTY
            # Clip both outer quarters. A monitor is never a camera.
            yield x, y + 500, (GREEN if x < 460 else BLUE) if live and 260 < x < 660 else EMPTY
            yield x + 1000, y + 500, EMPTY


def inspect(pic, live):
    for x, y, color in expected(live):
        p = pic.getpixel((round(pic.width * x / 1920), round(pic.height * y / 1080)))
        if max(abs(a-b) for a, b in zip(p, color)) > 4:
            return (x, y), color, p
    return None


def run(tmp):
    flags = ["--ignored", "--exact", TEST, "--nocapture", "--test-threads=1"]
    if len(sys.argv) == 3:
        command = [str(Path(sys.argv[2]).resolve()), *flags]
    else:
        command = ["cargo", "test", "--locked", "--bin", "freeshow-gpui", "--", *flags]
    env = dict(os.environ, XDG_DATA_HOME=str(tmp), XDG_CONFIG_HOME=str(tmp / "config"),
               RUST_MIN_STACK="16777216", LP_NUM_THREADS="2")
    logfile = OUT / "camera-item.log"
    with logfile.open("wb") as log:
        app = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            limit = time.monotonic() + (60 if len(sys.argv) == 3 else 1800)
            for name, live in [("preview", False), ("on-air", True), ("stop", False)]:
                mismatch = "No audience window"
                while time.monotonic() < limit and app.poll() is None:
                    audience = window("FreeShow • Output")
                    if audience:
                        mismatch = inspect(grab(audience, "camera-" + name), live)
                        if mismatch is None:
                            print("Verified", name, flush=True)
                            break
                    time.sleep(.16)
                else:
                    raise RuntimeError(f"Camera {name} failed at {mismatch}. See {logfile}")
            if app.wait(timeout=30):
                raise RuntimeError(f"Camera test exited abnormally. See {logfile}")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
