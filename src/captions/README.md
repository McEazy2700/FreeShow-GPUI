# Native captions

In Edit, choose **Add captions** on a slide. The preview uses sample text so
you can place the item and adjust the font, alignment, color, backdrop and
timeout. You can also import a FreeShow slide with a `captions` item.
The native renderer uses the item rectangle, common text styles from
`captions.style`, and `captions.showtime` in seconds.

Take the slide, then open **Live → Captions** (Ctrl+0 opens Live).
All visible caption items share one local feed. The panel shows the current
message separately from the private draft. The green Captions button returns
to the panel while the feed is active.

* Type a draft and click **Send caption** to replace the feed. Changing or
  erasing the draft does not change the live message. By default each item
  expires after its own timeout, from 1 to 60 seconds. Toggle **Use item
  timeout** to **Hold until stopped** before sending to keep the next
  message on screen. A held message can follow you to another slide with a
  caption item.
* Choose **Find scripture** to review references from this draft using
  [an installed Bible](../scripture/README.md#review-spoken-references).
  Stop speech input first. You can also copy a subtitle cue to the draft.
  The lookup stays private and leaves live captions and slides untouched.
  Editing the draft cancels pending suggestions.
* For video, choose a local UTF-8 `.srt` or `.vtt` file with **Choose file…**.
  Review the cues with Previous and Next. **Copy to draft** lets you edit and
  send a cue manually. To synchronize the file, take a video and choose
  **Start for current video**. Positive delays show captions later. Adjust
  the offset by 100 ms or one second, up to a minute either way.
  Pauses, seeks and loops follow the decoder position. Hiding the background
  suppresses timed subtitles. Ending or replacing the video stops the timed
  feed. Start it again explicitly for a new video.
* **Stop captions** clears the live feed even when locked. **Remove file**
  releases the in-memory track. The draft and loaded subtitles are local to
  the session. The show saves item styling only. Output capture or broadcast
  includes visible captions just like any other projected text.

Imported room IDs, translation settings and speech credentials cannot
start recognition. Other FreeShow item properties are preserved when
editing a show, so review source files before sharing them with others.

## Offline speech on Windows

1. Get consent from everyone in microphone range. Keep the operator display
   private. Stop any current caption feed. Open **Live → Captions → Offline
   speech…** and choose **Scan devices**. This lists local speech languages
   and input names without opening the microphone.
2. Check both the language and input. Use **Next language** and **Next
   microphone** if more than one is available. Select **Review private
   preview** and **Start private microphone** to check recognition locally.
   Only the latest completed phrase appears on the desk. Screen capture of
   the desk itself can show this text.
3. Choose **Stop speech microphone**. Wait for the red indicator to clear.
   Stopping discards the preview. To publish new speech, choose **Review live
   captions** and **Start LIVE microphone**. This starts a fresh session.
   New phrases automatically replace the current caption on every visible
   captions item. Their normal display timeouts apply. Recognition errors
   are possible and live captions may be recorded or broadcast.
4. Use **Speech mic · Stop** in the header at any time. **Stop captions**,
   **Clear all**, locking, leaving Captions and exiting also stop this input.
   Stopping discards pending speech and clears the speech caption. The
   indicator remains until the worker exits. After four hours a session
   ends automatically. Review the devices again to restart.

This uses the Windows in-process SAPI recognizer with installed Microsoft
desktop speech tokens (`MS-<locale number>-80-DESK`). It requires a Windows
desktop speech language supporting dictation and desktop microphone access.
A Windows voice for reading text aloud alone is insufficient. Inputs need a
stable Windows endpoint ID and a distinct WinMM name. If two devices have
the same name, rename one in Windows and scan again. Changed or missing
endpoints require a fresh review. There is no shared, default or online
recognition fallback. On other platforms use a draft or subtitle track.

FreeShow saves no speech recording or transcript. It sends no speech to a
server and disables audio retention in SAPI results. Windows manages the
installed language and recognition profile. These settings are independent
of Live → Microphone, recordings and other apps using the same input.
Recognition returns final phrases only. The latest result replaces an
unread one. The normal caption limits apply, including 512 characters
and six lines. Speech has no automatic translation or speaker separation.

### Local controller

Enable the [local API](../api/README.md), open **Review private preview**
and choose **Allow one API mic start · 30 s**. An authenticated POST or
WebSocket request can now start the selected microphone for private
preview only.

```json
{"action":"smart_toggle_stt","value":true}
```

For a stop, choose **Allow one API stop · 30 s** during the current
session and use `false`. Both boolean values and the strings `"true"` and
`"false"` work. Omitting `value` toggles the current state subject to the
same approval. Each approval lasts 30 seconds, covers one operation,
and applies only to a new request in the same API session. **Revoke**
cancels it. The caller cannot select hardware, read phrases, enable live
publication or reuse a previous approval.

### Verification limits

The speech tests run on synthetic inputs. They exercise permissions,
device identity, bounded result handling, private preview, live caption
delivery and late results after locking without starting a recognizer or
opening any microphone. Cross-compilation checks the Windows bindings.
It does not measure recognition quality, latency or hardware compatibility.

## File support and verification

The file picker loads a snapshot of a regular file up to 2 MiB and 20,000
cues. Use file-relative times and millisecond precision. Cues are plain
text, at most 512 characters and six lines. Four simultaneous cues and eight
combined lines are supported within the merged-text limits. Positioning,
styles, regions and word-level timing are ignored. WebVTT timestamp maps
are unsupported. Files are never inferred from video paths.

Run `cargo test captions::tests` for parser, timing and editing tests. The
ignored operator window test also exercises draft isolation, sending, lock,
stopping, unarmed subtitles and cue copying. Run desktop tests only inside
a private Xvfb display because they generate real keyboard and mouse events.

For the native rendering regression test, use the same temporary profile
and 1600×900 private Xvfb environment as `scripts/desktop-test.sh`. Run
`/usr/bin/python3 src/captions/desktop.py OUTPUT_DIR target/debug/freeshow-gpui`.
It types into the draft, checks the audience rendering with OCR and color
samples, erases the draft while the caption is live, and compares every
pixel before sending and after stopping.

### Timed subtitle playback regression

Use the same isolated display for
`/usr/bin/python3 src/captions/timed.py OUTPUT_DIR target/debug/freeshow-gpui`.
In addition to the desktop test packages, install Python GObject bindings
for Gio, dbus-daemon, FFmpeg with libvpx encoding, and GStreamer playback,
Matroska and VP8 plugins. Run with an empty English test profile.

The script generates two 13-second videos without audio tracks. A private
D-Bus daemon hosts a test file chooser so GPUI receives only the two local
sidecars after real button clicks. This exercises the application's normal
picker response, file loading, review and playback code, without opening a
system dialog or changing the desktop's portal. The test reads program
pixels and OCRs the lower third. It verifies that SRT stays private before
Start, survives a pause beyond the cue duration, follows forward and
backward seeks, and stops on a replacement video. It then loads WebVTT,
seeks to two later cues, resumes and checks that a cue extending past the
end is removed both at end of playback and on replay.

### WinRT and GStreamer transport

The ignored test below runs without a window or external services.
It uses the production video decoder and the subtitle clock on Windows
(WinRT and D3D11) and Linux (GStreamer). The repository's H.264 fixture
has no audio track. The test also checks that playback stays muted.

```sh
cargo test --locked --release -p freeshow-gpui --bin freeshow-gpui captions::winrt::native_subtitle_transport -- --ignored --exact --nocapture --test-threads=1
```

A successful run prints `FREESHOW_SUBTITLES_TEST=PASS`. Require this marker
and a successful exit in CI to catch a missing test. Install a native H.264
decoder and MP4 demuxer on Linux. Windows requires Media Foundation and
D3D11 hardware or WARP. Unavailable codecs or absent decoded frames fail
the test, so it does not silently pass on unsupported runners.

The test pauses the native video past two cue boundaries, checks
forward and backward seeks against decoded color patches and SRT text,
then opens the same file again at the same position. The old feed must
reject the new decoder even while the old identity is still alive.
After explicitly arming WebVTT, playback moves into the next cue and
then stops. The final cue extends beyond the fixture and must clear at
native end of stream. The Xvfb test above covers rendered program pixels
and the file picker response separately.
