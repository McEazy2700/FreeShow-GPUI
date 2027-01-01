# Live questions, effects and clocks

Use the authenticated local API over a WebSocket or REST POST. These commands follow the desk’s output lock. A saved show cannot enable the listener. Use `get_state` to read the current `revision` for project and content edits. Revision numbers apply to the current running session.

## Questions

Send a saved interaction ID from the current project.

```json
{"action":"interaction_start","id":"survey"}
{"action":"interaction_next","id":"survey"}
{"action":"interaction_previous","id":"survey"}
{"action":"interaction_stop","id":"survey"}
```

- Start opens a local host. A single question opens immediately. A sequential quiz with multiple questions waits for Next. Repeating Start on the active ID keeps the current round and scores.
- On a scored question, Next first closes voting for review. Next again advances. Previous on the first question goes back to waiting. Navigating away clears permission to display prior replies. Stop ends the session and discards its in-memory responses.
- The desk hosts one interaction at a time. Inviting participants on LAN and showing answers, names or responses require action in the [host panel](../interaction/README.md). These requests do not connect to the upstream hosted service.

## Effects

```json
{"action":"id_start_effect","id":"ocean"}
```

The supplied ID must name a [built-in preset](../effects/presets.json). The output uses the locally saved speed, opacity, position and duration. The operator’s private audition stays untouched. Use the Effects drawer to clear only the effect.

## Metronome

```json
{"action":"start_metronome","tempo":120,"beats":4}
{"action":"start_metronome","metadataBPM":true}
```

Tempo is a whole number from 1 to 320. Beats per bar range from 1 to 16. Missing fields keep their current values. The metadata flag chooses the selected show’s BPM and falls back to 120. The visual clock starts immediately. If the operator has enabled audible clicks locally, the new settings also apply to them.

## Slide timers

```json
{"action":"start_slide_timers"}
{"action":"start_slide_timers","showId":"active","slideId":"opening","overlayIds":["announcement"]}
```

With no slide ID, this starts linked counters on the live slide. With a slide ID, the show defaults to the operator’s selection. Overlay IDs are optional. The desk validates all referenced counters before starting them together. Repeated references start once. A missing overlay, an unavailable timer or a clock or event target cancels the request. The action does not switch the slide or replace the selected display timer.
