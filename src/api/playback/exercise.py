"""Opt-in extension for scripts/live_api.py in a private Xvfb display.

Use a debug build with FREESHOW_PLAYBACK_TEST=1. Only the audience output
is captured. Native review clicks use static control positions from the
test probe without capturing the password or the settings window.
"""
import json
import os
import re
import shutil
import subprocess
import time
import wave

from PIL import Image
from visual import OUT, ROOT, grab, wait_for, window
from selection import click


def fixture(profile, path):
    assert os.environ.get("DISPLAY") == os.environ["FREESHOW_TEST_DISPLAY"]
    profile.mkdir()
    audio = profile / "Silence.wav"
    with wave.open(str(audio), "wb") as out:
        out.setparams((1, 2, 24000, 0, "NONE", ""))
        out.writeframes(bytes(2 * 24000 * 90))
    background = profile / "Blue.png"
    Image.new("RGB", (640, 360), (14, 96, 225)).save(background)
    motion = profile / "Motion.mp4"
    shutil.copyfile(ROOT / "tests/fixtures/motion.mp4", motion)
    doc = json.loads(path.read_text())
    doc.update(audio=[str(audio)], media=[str(background), str(motion)])
    path.write_text(json.dumps(doc))
    library = dict(arrival=dict(
        name="Arrival", songs=[str(audio), str(audio)], volume=.52,
        crossfade=.1, autoNext=True, loop=True,
        gpuiCues=[dict(name="One"), dict(name="Two", startMs=1000)]
    ))
    (profile / "audioPlaylists.json").write_text(json.dumps(library))


def exercise(desk, query, send, profile, path):
    assert os.environ.get("FREESHOW_PLAYBACK_TEST") == "1"
    assert profile.parent == path.parent
    audio = str(profile / "Silence.wav")
    log = OUT / "api-app.log"
    probe = re.compile(r"^PlaybackButton (.+?) (\d+) (\d+) (\d+)$", re.M)

    def press(label, index=0):
        def target():
            buttons = {}
            for name, number, x, y in probe.findall(log.read_text(errors="replace")):
                if name in ("Review playback", "Close review"):
                    buttons.clear()
                buttons[name, int(number)] = (int(x), int(y))
            return buttons.get((label, index))

        print("Pressing playback control", label, index, flush=True)
        click(desk, wait_for(target))

    def items():
        result = query("get_playback_items")
        assert str(profile.parent) not in json.dumps(result)
        return {v["type"]: v["id"] for v in result}

    def allow(kind, index=0):
        press("Inspect", index)
        press("Allow playback")
        wait_for(lambda: kind in items())

    assert not items()
    assert not query("get_playlists")["arrival"]["canStart"]
    send("play_audio", 400, path=audio)
    send("start_playlist", 400, id="arrival")
    press("Review playback")
    allow("audio")
    press("Saved playlists")
    allow("playlist")
    press("Media files")
    allow("image")
    allow("video", 1)
    clear = items()
    assert set(clear) == {"audio", "video", "image", "playlist"}
    assert query("get_playlists")["arrival"]["canStart"]
    assert str(profile) not in json.dumps(query("get_playlists"))
    send("play_audio", 400, path=str(profile / "Unknown.wav"))
    send("play_media", 400, id=clear["audio"])
    send("lock_output", value=True)
    send("play_audio", 423, id=clear["audio"])
    send("start_playlist", 423, id="arrival")
    send("play_media", 423, id=clear["video"])
    send("lock_output", value=False)

    def status(channel):
        return query("get_playing_audio_state", channelId=channel) or {}

    def playing(channel):
        s = status(channel)
        return s.get("time", 0) > .1 and s.get("duration", 0) > 80 and not s.get("paused")

    send("play_audio", path=audio)
    wait_for(lambda: playing("main"))
    send("pause_audio", channelId="main")
    wait_for(lambda: status("main").get("paused"))
    send("audio_seekto", channelId="main", seconds=4)
    send("resume_audio", channelId="main")
    wait_for(lambda: status("main").get("time", 0) >= 4)
    send("start_audio_effect", id=clear["audio"])
    wait_for(lambda: playing("main"))
    send("name_start_playlist", value="ARRIVAL", channelId="deck_b")
    wait_for(lambda: playing("deck_b"))
    assert query("get_playlist", id="arrival")["channelId"] == "deck_b"
    send("playlist_next", channelId="deck_b")
    wait_for(lambda: query("get_playlist", id="arrival")["index"] == 1 and playing("deck_b"))
    send("playlist_previous", channelId="deck_b")
    wait_for(lambda: query("get_playlist", id="arrival")["index"] == 0 and playing("deck_b"))
    send("start_playlist", id="arrival", channelId="deck_a")
    wait_for(lambda: playing("deck_a"))
    send("mute", channelId="deck_a", value=True)
    assert status("deck_a")["muted"] and not status("deck_b")["muted"]
    assert status("main")["id"] == "main"
    send("stop_audio", channelId="deck_b")
    assert not status("deck_b") and playing("deck_a")
    send("clear_audio")
    assert all(not status(channel) for channel in ("main", "deck_a", "deck_b"))
    print("Validated local review, lock, audio seek, effect, deck isolation and clear", flush=True)

    # Only take audience captures once the dedicated output window is visible.
    send("toggle_output", id="audience", value=True)
    audience = wait_for(lambda: window("FreeShow • Output"))
    assert audience != desk
    wait_for(lambda: "IsViewable" in subprocess.check_output(["xwininfo", "-id", audience], text=True))
    send("play_media", id=clear["image"])

    def blue(case="background"):
        shot = grab(audience, "api-playback-" + case)
        r, g, b = shot.getpixel((shot.width // 2, shot.height // 2))
        return r < 30 and 80 < g < 110 and b > 205

    wait_for(blue)
    send("play_media", id=clear["video"])
    wait_for(lambda: query("get_playing_video_state")["duration"] > 1)
    status_video = query("get_playing_video_state")
    assert status_video["muted"] and status_video["loop"]
    def motion_ready():
        shot = grab(audience, "api-playback-video")
        return any(hi - lo > 80 for lo, hi in shot.getextrema())

    wait_for(motion_ready)
    send("clear_background")
    wait_for(lambda: max(hi for _, hi in grab(audience, "api-playback-clear").getextrema()) < 8)
    send("toggle_output", id="audience", value=False)
    time.sleep(.5)
    press("Revoke all")
    wait_for(lambda: not items())
    send("play_audio", 400, path=audio)
    send("play_media", 400, id=clear["video"])
    send("start_playlist", 400, id="arrival")
    print("Validated approved media backgrounds, clearing and revoked starts", flush=True)
