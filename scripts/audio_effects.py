"""Verify non-destructive playlist processing without playing any audio.

Run inside a private 1920x1280 Xvfb with xfwm4 and FREESHOW_TEST_DISPLAY=$DISPLAY.
    /usr/bin/python3 scripts/audio_effects.py OUTPUT_DIR target/debug/freeshow-gpui
"""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import wave

from selection import click
from startup import close_window
from visual import OUT, display, grab, send, wait_for, window, x


def run(binary, folder):
    profile = folder / "FreeShow-GPUI"
    profile.mkdir()
    source = folder / "Calibration.wav"
    with wave.open(str(source), "wb") as pcm:
        pcm.setparams((2, 2, 48000, 0, "NONE", ""))
        pcm.writeframes(struct.pack("<hhhh", 8192, 4096, -8192, -4096) * 24000)
    before = source.read_bytes()
    lists = profile / "audioPlaylists.json"
    lists.write_text(json.dumps(dict(lab=dict(name="Sound check", songs=[str(source)] * 2))))
    shortcut = dict(key="p", primary=True, alt=False, shift=False)
    (profile / "shortcuts.json").write_text(json.dumps(
        dict(preset="FreeShow", bindings=dict(playlists=[shortcut]))))
    with (OUT / "audio-effects.log").open("wb") as log:
        env = dict(os.environ, XDG_DATA_HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                   LP_NUM_THREADS="2", FREESHOW_FRAME_PROBE="1")
        app = subprocess.Popen([binary], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            desk = wait_for(lambda: window("FreeShow GPUI - Frame ready"))
            time.sleep(.75)
            x.XMoveResizeWindow(display, int(desk, 16), 55, 50, 1660, 1120)
            x.XFlush(display)
            time.sleep(.9)
            x.XSetInputFocus(display, int(desk, 16), 2, 0)
            x.XFlush(display)
            time.sleep(.4)
            send("Control_L+p")
            # Wait on button backgrounds before sending the next click. Under
            # software rendering the first frame can lag behind the resize.
            button = (53, 59, 74)
            active = (185, 9, 114)

            def check(xy, color=button):
                def ready():
                    pic = grab(desk, "audio-effects")
                    return pic if pic.size == (1660, 1120) and pic.getpixel(xy) == color else None
                return wait_for(ready)

            check((564, 385))
            click(desk, (580, 395))   # Cue
            check((1187, 367))
            click(desk, (1213, 376))  # Effects
            check((340, 566))
            for xy in [(351, 572), (679, 572), (1070, 572)]:
                click(desk, xy)       # Input -1 dB, 170 Hz +1, 12000 Hz -1
            click(desk, (392, 607))
            click(desk, (492, 607))
            click(desk, (800, 510))   # Move off the active button to clear hover
            check((345, 597), active)
            check((447, 597), active)
            check((344, 780))
            click(desk, (392, 786))   # Render copy
            check((344, 828))
            assert "gpuiCues" not in json.loads(lists.read_text())["lab"]
            click(desk, (390, 838))   # Apply to cue
            updated = wait_for(lambda: json.loads(lists.read_text())["lab"].get("gpuiCues"))
            dry, wet = updated[1], updated[0]["effects"]
            assert "effects" not in dry and not wet["bypass"]
            s = wet["settings"]
            assert s["bands"] == [0, 1, 0, 0, 0, -1] and s["gain"] == -1
            assert s["compressor"] and s["limiter"]
            assert source.read_bytes() == before
            rendered = profile / "audio-renders" / wet["file"]
            with wave.open(str(rendered), "rb") as pcm:
                assert (pcm.getnchannels(), pcm.getframerate(), pcm.getnframes()) == (2, 48000, 48000)
                samples = struct.unpack("<96000h", pcm.readframes(48000))
                assert 6500 < max(map(abs, samples)) < 7000
                assert max(map(abs, samples[-400:])) < 3200
            print("Confirmed rendered peaks, dynamics, separate cues and unchanged source.", flush=True)
            close_window(desk)
            assert app.wait(timeout=15) == 0
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        run(Path(sys.argv[2]).resolve(), Path(folder))
