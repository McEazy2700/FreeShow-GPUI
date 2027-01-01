# Start approved local playback

An authenticated client can start an audio track, an effect, a saved playlist, or a background from the current project's Media drawer. The operator allows each item locally. **Starting the API grants no permission to issue these five start commands.** Other API controls, including live slide selection with linked media and transport of existing players, remain available as described in the [local API guide](../README.md).

## Operator setup

1. Add local files in **Audio** or **Media**, or prepare and save a [playlist](../../audio/README.md).
2. Open **Settings → FreeShow API**. Enable the local API and select **Review playback**.
3. Choose **Audio files**, **Media files** or **Saved playlists**. Select **Inspect**, verify the local file paths and choose **Allow playback**. For a playlist, review all pages first. A cue with enabled effects shows the processed file that will actually play.
4. Under **Allowed items**, remove individual permissions with **Revoke**. **Revoke all** removes every approval. **Stop API** ends the session and forgets approvals, including in-progress reviews.

Every client with this session's password can start the approved items. Revoking permission prevents new start requests. An already running playlist keeps its reviewed snapshot and can continue through its remaining cues. Use **Stop** in a deck to stop that playlist, or **Stop** in the Audio drawer to silence Main and both decks.

## Client requests

Send one JSON object per authenticated WebSocket request or REST POST. The five start commands reject GET. On success REST returns 204 and WebSockets send no response. Use the query commands to observe actual player status.

```json
{"action":"get_playback_items"}
```

This local query returns an array in `data`. Each entry has `type` (`audio`, `image`, `video` or `playlist`), an `id` and a `name`. For files the name is the basename and the ID lasts only for this approval. Playlists retain their saved ID and add `songCount`. The `get_playlists` catalog includes a `canStart` flag for each saved list. These queries check library membership and permissions. File availability is checked when starting the player.

### Main audio

Replace the example IDs with values returned by `get_playback_items`.

```json
{"action":"play_audio","id":"audio-id"}
```

```json
{"action":"start_audio_effect","id":"effect-id"}
```

Both commands start an approved audio file on Main, replacing the previous Main track. The effect command is FreeShow's sound-effect playback alias. It does not render processing effects. Both playlist decks remain independent.

### Playlists

```json
{"action":"start_playlist","id":"playlist-id","channelId":"deck_a"}
```

```json
{"action":"name_start_playlist","value":"Arrival","channelId":"deck_b"}
```

Use the saved ID or a unique, case-insensitive exact name. `channelId` is optional. Omitting it uses the deck selected in the operator's playlist editor. The player shares the normal device route, shuffle order, trims, fades, processed cues and deck mute behavior.

```json
{"action":"get_playing_audio_state","channelId":"deck_b"}
```

```json
{"action":"playlist_next","channelId":"deck_b"}
```

```json
{"action":"stop_audio","channelId":"deck_b"}
```

Use `main`, `deck_a` or `deck_b` to query or control a particular player. Stopping audio without a channel clears all three. Playlist stepping applies only to decks.

### Backgrounds

```json
{"action":"play_media","id":"video-id","data":{"type":"video","loop":true,"muted":true}}
```

```json
{"action":"play_media","id":"image-id"}
```

Play Media replaces the background while preserving slide text and overlays. Videos default to muted and looping. `data.type`, when supplied, must match the file. Images use a snapshot of the first frame. Use `clear_background` to clear it. No web players, streaming URLs, PDF pages, cameras or capture devices are available through this command.

## Safety and limits

- The FreeShow `path` field is accepted in place of `id` for the three individual-file commands. It must match the approved absolute path exactly. The desk opens only its own stored path. Prefer session IDs so clients do not need the file location.
- Output lock and Edit mode block playback changes. Stop show timeline playback, recording or external timeline sync before remote starts. Do not replace a source that controls automatic advance. Stop camera or screen capture before changing backgrounds.
- Direct files must remain listed in the active project. A changed playlist needs a new review. Moving, removing or modifying a reviewed file can prevent playback. The player checks local metadata and media headers again on opening each track. As with manually started playlists, an unavailable cue may be skipped. Choose trusted local files. Metadata checks cannot detect every possible modification.
- No more than 24 grants are active at once, including up to six images. A reviewed playlist can have 1–256 tracks. Images are limited to 48 MiB, 24 megapixels and 16,384 pixels per dimension, then reduced to fit 1920 × 1080.
- Local checks reject relative paths, parent traversal, links, Windows reparse points, mapped network drives, UNC paths and unsupported containers. Unix mounts can appear as local directories. Actual codec support depends on the system media backend.

## Native regression exercise

On Linux, run `scripts/live_api.py` in the project's isolated Xvfb test setup with a debug binary and `FREESHOW_PLAYBACK_TEST=1`. The [exercise](exercise.py) generates a silent WAV and a solid image in the temporary profile and reuses the repository's synthetic motion fixture. It sends real XTest clicks and authenticated loopback requests. The test checks progressing media positions, deck routing, mute, pause, seek, clearing, permission revocation and audience frames. It does not measure physical speaker output. The debug-only probe reports static button labels and coordinates, without capturing the settings screen or credentials.
