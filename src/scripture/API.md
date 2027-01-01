# Present a passage from the local API

First [import a Bible](README.md) in the native Scripture drawer. Use an edition you have permission to present. The [local API](../api/README.md) accepts these commands from authenticated clients on this computer over WebSocket or optional REST JSON POST. Send each JSON object separately. Scripture commands are unavailable over GET.

## Preview before presenting

Suppose the imported edition appears as **Study** in the drawer and includes the book of John. Select a passage for review without changing the live slide or adding a show.

```json
{"action":"start_scripture","id":"Study","reference":"John 3:16-18","play":false}
```

Use the exact edition name displayed in the drawer, including a suffix such as ` (2)` when present. Omit `id` to use the active edition or the saved choice on a fresh start. A saved comparison pair uses the existing book links and verse offsets. Missing or ambiguous matches stop the request. The API cannot import an edition, open an arbitrary file or access an online Bible service.

Review the selected verses in Scripture. Send the request with `play:true` to add an editable passage and take its first slide live. **Omitting `play` also presents immediately.**

```json
{"action":"start_scripture","id":"Study","reference":"43.3.16,17,18","play":true}
```

The two examples select the same verses in this edition. The numeric form uses the 66-book numbering from the XML importer. Book 43 maps to John by its English or OSIS name even when earlier books are absent. For translated or nonstandard book names, use the edition’s own name in the reference. The client never guesses by position.

Named references support chapters, ranges, verse lists and unambiguous abbreviations. An entire book, a phrase search or an ambiguous reference cannot be played with this command. Each request can select up to 250 verses and 256 KiB of local text and references across the editions. Remote passages require literal text without braces.

## Navigate

```json
{"action":"scripture_next"}
```

```json
{"action":"scripture_previous"}
```

- In preview, the commands move the selection without taking it live.
- While the selected generated passage is live, they advance or reverse one slide at a time, including the parts of a long verse. At either end, they select an adjacent group of the same verse count where available. They can cross chapters and books. They stop at the edition boundaries.
- Clearing the live slide, taking an unrelated cue or editing the generated show prevents automatic live navigation. Use `start_scripture` to begin presenting again.
- A new live passage uses the same project save, undo and reference history as **Add & present**. The app can reuse up to 32 recently generated, unchanged shows while their original copies remain in the project. It never overwrites an edited show to make it match an incoming request.

## Timing and safeguards

Open the edition in Scripture ahead of the event for immediate feedback. Opening a different edition or loading the first one runs in the background. Successful command delivery acknowledges the request. Check the operator status and `get_live_cue` to confirm playback. Wait for a pending load to finish before issuing another scripture command.

A late result is discarded after three seconds or if the API session, active cue, project shows or operator selection changed during the load. Output lock, Edit mode, a pending scripture search and unsaved quick edits or scene drafts block commands. Project locks block live passage changes. A preview never writes a show or adds a history entry. Selecting a different edition can update the saved edition preference.
