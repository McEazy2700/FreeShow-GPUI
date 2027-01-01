# MIDI and OSC

Choose **Settings → MIDI and OSC**. All devices and UDP ports start disconnected. The desk saves learned bindings and outgoing slide messages in `controls.json` in the app data folder. It does not save the OSC listener key or reconnect devices automatically.

## MIDI

For reviewed imported messages, value-specific learning and the local `send_midi` API, see [MIDI output review](../src/controls/README.md).

1. Click **Scan devices**. If more than one device appears, use **Cycle** to choose the input or output. Click **Connect**.
2. Choose a command under **Input mappings**, press **Learn**, then send one event. A new mapping replaces the previous mapping for that event. For a slide-specific trigger, select that slide first and choose **Selected slide**.
3. Under **MIDI output**, enter a message. **Test now** sends immediately. **Save to slide** assigns the message to the selected slide. **Notes off** releases tracked notes, and disconnecting attempts release again.

Use channels 1–16 and values 0–127. Examples include `control 1 7 100`, `program 2 4`, `noteon 1 36 100` and `noteoff 1 36 0`. A note-on with velocity zero is a note-off. Learned inputs match device name, message type, channel and number. The default matches every controller value, including zero. Exact value learning can distinguish press and release. Use note-on for momentary pedals that should trigger on press only.

**Presets** enables these note-on shortcuts. Learned mappings take priority, followed by matching slide MIDI actions embedded in the current show.

| Channel | Note | Action |
| --- | --- | --- |
| 1 | 0, 1 | Next or previous slide |
| 1 | 2, 3, 4 | Next show, previous show or next group |
| 3 | 0, 1, 2, 3, 4, 5 | Clear all, background, text, overlays, audio or advance timer |
| 5 | 1, 2 | Select project item or slide. Velocity 1 selects the first item |

## OSC over UDP

Use loopback `127.0.0.1:5505` for local control. For a trusted LAN, enter the computer's private IPv4 address and port, then set a session key of at least 12 characters. Click **Listen**. A key is optional on loopback. When a key is set, include it as an OSC string argument or as the `auth` field in the first JSON string argument. OSC sends data in plain text. Avoid untrusted networks and keep secrets out of saved output messages.

Choose a separate private or loopback destination and click **Enable** for outgoing OSC. **Test** sends a single message. For example, `/lighting/scene 4 true` sends an integer and a Boolean. A JSON object following the address travels as one OSC string. **Learn** binds an incoming path regardless of its argument values.

| Incoming path or message | Result |
| --- | --- |
| `/freeshow/slide/next`, `/freeshow/slide/previous` | Step through slides |
| `/freeshow/slide/0`, `/freeshow/index_select_slide {"index":0}` | Take the first slide |
| `/freeshow/show/<id>/open`, `/freeshow/show/<id>/start` | Select a loaded show or start it |
| `/freeshow/index_select_project_item 1` | Select the second item |
| `/freeshow/clear/all` | Clear all layers. Also accepts `background`, `slide`, `audio`, `overlays`, `drawing` and `next_timer` |
| `/freeshow/timer/<id>/start` | Start a named timer. Also accepts `pause` and `stop` |
| `/freeshow/timer/stop` | Stop timers |
| `/freeshow/set_next_slide_timer 15` | Advance in 15 seconds |
| `/freeshow/video_seekto 4.5`, `/freeshow/audio_seekto 4.5` | Seek in seconds |
| `/freeshow/change_volume 60` | Set audio volume to 60 percent |

## Scope and verification

- Locking the desk or opening the editor blocks incoming playback actions. MIDI and OSC inputs cannot unlock the desk. Slide messages are suppressed during MIDI or OSC playback commands to prevent feedback. Relearn a slide mapping after reordering it.
- One input and one output per protocol can be active. Each slide can store one outgoing message per protocol. The desk accepts up to 256 learned bindings and 256 outgoing assignments. It does not import a separate Electron actions database.
- The listener accepts single messages and immediate, flat OSC bundles. It drops packets over 4096 bytes, nested or scheduled bundles and unsupported argument types. Bursts can be dropped. UDP does not guarantee delivery.
- Run `cargo test -p freeshow-controls` for MIDI codec, routing, validation, port policy, bundle and loopback tests. Linux builds need the ALSA development package, such as `libasound2-dev`. The desktop operator scenario exercises GPUI learning, lock and editor behavior, slide output and loopback suppression. Rehearse with the actual MIDI devices and LAN controller before a live event.
