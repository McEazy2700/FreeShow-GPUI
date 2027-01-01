# Local FreeShow API

## Connection

Open **Settings → FreeShow API**, copy the session password and enable WebSockets or WebSockets + REST. The server binds to IPv4 loopback and accepts up to four connections. Keep the password private. An authenticated client can read show content and control live outputs, including taking slides with linked media. Clients can also create shows and edit text, templates, chords and arrangements, choose scripture, change output styles and stage layouts, and update played marks, local variables and saved timer settings. Stopping the API disconnects clients and discards their subscriptions.

- Raw WebSockets use `ws://127.0.0.1:5505/` by default. Include an HTTP `Authorization` header with a Bearer token in the upgrade request.
- Socket.IO clients use Engine.IO 4 with WebSocket transport and a `password` field in connection auth. Send and receive objects on the `data` event.
- Optional REST accepts JSON POST requests to `/` and GET requests with `action` and optional JSON-encoded `data` parameters. Use a Bearer token or an `X-API-Key` header. The separate REST port defaults to 5506. Browser origins, URL credentials and callback URLs are unsupported.

Send one JSON object per request. Successful control commands are silent over WebSockets and return HTTP 204 over REST. Project management requests return a review or change summary on both transports. Queries return an object with `action` and `data`. Selection indices start at 1. Arrangement edits use zero-based positions. Response indices start at 0. Cue `number` starts at 1.

```json
{"action":"index_select_slide","index":2}
```

```json
{"action":"get_live_cue"}
```

## Supported operations

| Area | Requests |
| --- | --- |
| Project and shows | `get_projects`, `get_project`, `get_shows`, `get_show`, `get_show_layout`, `get_groups`, `get_slide`, `get_plain_text`, `get_categories`, `get_actions` |
| [Reviewed project actions](../macros/README.md#run-actions-from-a-local-controller) | `get_actions`, `run_action`, `name_run_action`, `toggle_action` |
| [Planning Center updates](../services/README.md#refresh-a-linked-service) | `sync_content_provider`, `get_content_provider_sync` |
| [Show content](content/README.md) | `get_templates`, `set_plain_text`, `set_show`, `set_template`, `create_show` |
| [Show transposition](../transpose/README.md) | `transpose_show_up`, `transpose_show_down` |
| [Project Home and active project edits](projects/README.md) | `get_projects` with `scope: "shelf"`, `id_select_project`, `index_select_project`, `name_select_project`, `create_project`, `rename_project`, `add_to_project`, `remove_project_item` |
| [Arrangement edits](arrangement/README.md) | `change_layout`, `disable_slide`, `add_group`, `rearrange_groups`, [`set_next_slide_timer`](arrangement/README.md#automatic-slide-advance) |
| [Local scripture](../scripture/API.md) | `start_scripture`, `scripture_next`, `scripture_previous` |
| [Transitions and slide animation](../timeline/API.md) | `change_transition`, `change_slide_timeline_speed` |
| Output styles and stage layouts | `get_outputs`, `get_output_styles`, `get_stage_layouts`, `change_output_style`, `id_select_output_style`, `change_stage_output_layout`, [`id_select_stage_layout`](../stage/README.md#switch-the-guests-layout-from-a-controller) |
| [Live questions, effects and clocks](LIVE.md) | `id_start_effect`, `interaction_start`, `interaction_stop`, `interaction_next`, `interaction_previous`, `start_metronome`, `start_slide_timers` |
| [Archive local copies](archive/README.md) | `delete_show`, `delete_project`, `restore_show`, `restore_project` with one-time local approval and preview |
| End session | `close` requests local confirmation under **Quit request → FreeShow API**. Only **Save and quit** on the desk stops outputs. The prompt expires in 30 seconds and accepts one request per minute. |
| [HTTP emitter](emitters/README.md) | `send_rest_command` and `emit_action` for one exact locally reviewed HTTP signal |
| [Slide image](../slide_image/README.md) | `get_slide_thumbnail` for the locally reviewed still |
| [Approved thumbnails](thumbnails/README.md) | `get_thumbnail_items`, `get_thumbnail`, `get_pdf_thumbnails` with separate operator approval |
| [Song usage](../usage/README.md) | `toggle_log_song_usage` with separate session permission, `log_song_usage` status |
| Played marks | `mark_active_as_played`, `unmark_all_as_played` |
| Show timeline | `start_timeline`, `pause_timeline`, `stop_timeline`, `set_timeline_time` |
| Drawing | `change_draw_zoom` |
| Project transport | `next_project_item`, `previous_project_item`, `index_select_project_item`, `name_start_project_item`, `id_select_show`, `name_select_show`, `start_show` |
| Cue transport | `first_slide`, `last_slide`, `next_slide`, `previous_slide`, `random_slide`, `next_group`, `previous_group`, `id_select_group`, `index_select_slide`, `id_select_slide`, `name_select_slide` |
| Audience feedback | `get_state`, `get_output`, `get_cleared`, `get_live_cue`, `get_next_cue`, `get_selected_cue`, `get_output_slide_text`, `get_output_group_name` |
| Variables | `change_variable`, `get_variables`, `get_variable`, `get_dynamic_value` and one-shot `isVariable` requests |
| Outputs | `lock_output`, `toggle_output_windows`, `toggle_output` with an ID from `get_outputs`, `restore_output`, `clear_all`, `clear_slide`, `clear_overlays`, `clear_background`, `clear_audio`, `clear_next_timer`, `clear_drawing` |
| Scenes | `get_scenes`, `start_scene`, `clear_scene` |
| Overlays | `get_overlays`, `id_select_overlay`, `name_select_overlay`, `index_select_overlay`, `clear_overlay` |
| Timers | `edit_timer`, `get_timers`, `id_start_timer`, `name_start_timer`, `id_pause_timer`, `name_pause_timer`, `id_stop_timer`, `name_stop_timer`, `pause_timers`, `stop_timers`, `timer_seekto`, `timer_seek_add`, `set_next_slide_timer` |
| Video | `toggle_playing_media`, `pause_video`, `resume_video`, `toggle_media_loop`, `toggle_media_mute`, `video_seekto`, `get_media_loop_state`, `get_playing_video_state` |
| Audio | `pause_audio`, `resume_audio`, `stop_audio`, `audio_seekto`, `mute`, `change_volume`, `get_playing_audio_data`, `get_playing_audio_state` |
| [Private Windows speech](../captions/README.md#offline-speech-on-windows) | `smart_toggle_stt` |
| [Audio streams](../audio/streams/README.md) | `get_audio_streams`, `start_audio_stream` |
| [Reviewed live video](../live/API.md) | `get_live_source_permissions`, `start_camera`, `start_screen`, `show_live_source` |
| [Local Spotify desktop](../spotify/README.md) | `spotify_play`, `spotify_pause`, `spotify_next`, `spotify_previous`, `spotify_fade_out` after local one-shot review on Windows |
| [WebRTC](../whip/README.md) | `start_webrtc_stream` and `stop_webrtc_stream` for a locally reviewed WHIP output |
| [RTMP](../rtmp/README.md) | `start_rtmp_stream` and `stop_rtmp_stream` for a locally reviewed audience output |
| [Icecast](../icecast/README.md) | `toggle_icecast` for one start or stop approved on the desk |
| [Reviewed MIDI](../controls/README.md) | `send_midi` once to an operator-approved output with an exact message |
| [Reviewed recording](../recording/README.md) | `start_output_recording`, `stop_output_recording`, `start_microphone`, `stop_microphone`, `toggle_audio_recording` |
| [OBS Studio permissions](../obs/README.md#local-api) | `get_obs_permissions`, `obs_set_scene`, `obs_start_livestream`, `obs_stop_livestream`, `obs_start_recording`, `obs_stop_recording` |
| [Approved playback](playback/README.md) | `get_playback_items`, `start_playlist`, `name_start_playlist`, `play_audio`, `start_audio_effect`, `play_media` |
| Playlists | `get_playlists`, `get_playlist`, `playlist_next`, `playlist_previous` |

### Styles and stage layouts

Use authenticated WebSockets or REST POST for the changes from Show transposition through Output styles and stage layouts. The operator lock and Edit mode block those changes. A scripture request **presents immediately** unless you specify `"play":false`. Slide animation speed ranges from −10× to 10×. Zero holds the current position. Media and show timelines run independently.

The three output lists are local extensions. Query `get_outputs` for each window's ID, name, type, active state and stage assignment. The primary IDs are `audience` and `stage`. Additional IDs persist in the local display configuration. Refresh IDs when changing computers. No request needs a file path.

- For an audience window, use a style ID from `get_output_styles`. The built-in IDs are `original`, `lower`, `contrast`, `key`, `portrait` and `classic`. Omitting `styleId` or sending the empty string resets to Original. The older `id_select_output_style` takes `id` instead of `styleId`.
- For a stage window, use a layout ID from `get_stage_layouts`. Choose `follow` for the designer, `default` for the built-in layout, or the ID of a saved layout.
- Omit `outputId` to affect **every** window of that type, including closed windows. A wrong output type, an open style editor on a target, a scene controlling that style, an invalid crop or a paired stage override stops the entire change. Settings persist across restarts. Use a previous ID to switch back.

```json
{"action":"change_output_style","outputId":"audience","styleId":"lower"}
```

```json
{"action":"change_stage_output_layout","outputId":"stage","stageLayoutId":"follow"}
```

### Automatic slide advance

**Change for previous GPUI controllers.** `{"action":"set_next_slide_timer","value":7}` now saves a seven-second delay across the selected arrangement and marks the last occurrence to return to the start. This follows FreeShow's layout behavior. It takes effect on the next take. For the previous one-shot countdown use `{"action":"set_next_slide_timer","scope":"live","value":7}`. Use authenticated WebSocket or REST POST for either form. GET now returns 405. OSC keeps its one-shot behavior. See [timing, loop markers and Undo](arrangement/README.md#automatic-slide-advance).

### Saved changes

Use authenticated WebSockets or REST POST. GET requests for these four actions return 405. For variable and timer edits the `key` field names an operation or property. Supply credentials separately. The output lock and Edit mode block writes.

- `mark_active_as_played` marks the selected project row. Specify `value` as true or false. Omit it to toggle. `unmark_all_as_played` clears the project in one undo step. An invalid or locked marked row stops the entire operation. Neither action advances the live slide. Read the resulting played flag on each show in `get_project` or `get_projects`.
- [`change_variable`](../variables/README.md#local-api) changes an existing simple number or text variable by ID, unambiguous name or one-based alphabetical index. Numeric changes respect local limits. Text must be literal. Use the normal project Undo to revert a change.
- `edit_timer` targets the ID of a saved local definition from `get_timers`. Check `canEdit`. Use `start` or `end` in whole seconds for counters, `time` in HH:MM or HH:MM:SS for wall clocks, and `event` for a local event ID on an event timer. Other keys include `name`, `showHours`, `overflow`, `warn`, `warnFlash`, `warnOffset` in seconds, `warnColor` and `overflowColor` as #RRGGBB, and `viewType` as time or line. Restore edits with Undo in Timers. A pending local edit to the same timer must be resolved first.

Send one object at a time and substitute IDs returned by the local desk.

```json
{"action":"mark_active_as_played","value":true}
```

```json
{"action":"change_variable","id":"counter","key":"increment","value":2}
```

```json
{"action":"edit_timer","id":"default","key":"start","value":120}
```

### Live controls

`start_timeline` plays the selected show arrangement from Show or Timeline. Select Show as the timeline scope. Repeating a play or pause keeps the requested state. `set_timeline_time` accepts `seconds` within the arrangement, including fractional seconds. Seeking during playback continues from that point. Seeking while paused waits for Play before taking the new cue. Stop rewinds. Recording and external timecode stay under local control.

From Show or Draw, `change_draw_zoom` accepts `size` from 110 to 400 percent. Use `x` and `y` as percentages from 0 to 100, defaulting to the center. Reset with size 100. The overlay disappears on leaving Draw or locking the output.

Use `get_scenes` to list the saved scene IDs, names, active flags and output bindings. An empty binding list targets every audience output. `start_scene` requires a saved scene ID. It uses the same live input and style checks as the operator and refuses to replace a pending scene edit. `clear_scene` accepts an output binding ID or `audience` for the primary audience. Omit the ID to clear all scenes. Both commands honor the output lock.

Both media types expose `get_playing_audio_time`, `get_playing_audio_duration` and `get_playing_audio_time_left` with matching `get_playing_video_time`, `get_playing_video_duration` and `get_playing_video_time_left` variants. Times are in seconds. Select an active audio channel with `channelId` set to `main`, `deck_a` or `deck_b`. The default is main audio or the first playing deck. Playlist navigation operates only on running decks. Volume accepts normalized gain from 0 to 1, percentages above 1 through 100, or −96 to 0 dB with `useDB` set to true.

Use `id` for ID commands, `value` for name commands, and `seconds` for seeks. A timer seek targets the displayed counter value, preserving running or paused state. Relative seek accepts signed whole seconds. Wall clocks and event deadlines cannot be repositioned. Use `get_timers` to identify counters. Overlay indices follow name order. Selecting an overlay toggles it unless an explicit boolean `value` accompanies its ID or index.

```json
{"isVariable":true,"keys":["show_name","slide_text","slide_text_next","slide_number","timer"]}
```

```json
{"action":"get_dynamic_value","value":"{show_name} • {slide_number} of {layout_slides}"}
```

## WebSocket subscriptions

Change-only subscriptions extend the original one-shot API. Send a list of one to six distinct topics. Each new list replaces the previous one on that connection. The default interval is 500 ms and the accepted range is 500–10000 ms.

```json
{"action":"subscribe","events":["slide","next","timers","audio"],"intervalMs":500}
```

After the acknowledgement, each initial value and later change uses the normal data envelope with an additional `event` field. For example, a blank output may send the following update.

```json
{"event":"slide","action":"get_live_cue","data":null}
```

Available topics are `state`, `output`, `slide`, `next`, `selected`, `cleared`, `overlays`, `timers`, `video`, `audio` and `playlist`. Send `{"action":"unsubscribe"}` to remove every topic. Oversized feedback removes that topic. Send periodic WebSocket pings for raw clients that would otherwise be idle for five minutes.

## Operator chat

Enable the API, then open **Operator chat**. A count appears in the toolbar for unread messages. Operators can select one reply to a prompt, or type a message and press **Send** or Enter. Incoming names are supplied by clients. Verify the sender separately before acting on a request. Chat text is never interpreted as a command or link. It is absent from slides, stage feeds, subscriptions, LAN remotes and saved projects. The operator can clear the history. Stopping the API also clears the draft, history and pending replies.

History sharing starts off. Choosing **Share history with API** in Operator chat lets authenticated clients request `get_chat_messages` for this session. The response lists messages from oldest to newest with read status, prompt choices and recorded replies. Sharing is unavailable during output lock or editing. Use **Stop sharing history** to revoke access. Clearing the log or stopping the API turns it off.

Send `send_chat_message` as a Socket.IO `data` event, raw WebSocket JSON or authenticated REST POST.

```json
{"action":"send_chat_message","id":"question-8","sender":"Lighting","text":"Ready for the cue?","options":["Ready","Wait"]}
```

Only `action` and `text` are required. The default sender is External. Missing IDs are generated locally. Socket.IO returns a `data` acknowledgment. Raw WebSockets and REST messages without options return the same object.

```json
{"id":"question-8","status":"received"}
```

- Socket.IO receives operator text on `chat_message` and choices on `chat_response`. Raw WebSockets receive `{"action":"chat_message","data":{...}}` or the corresponding `chat_response` envelope. All currently authenticated WebSocket clients receive operator messages and selected choices, including responses to REST prompts. Incoming message text is private to the operator. Clients joining later receive no replay.
- Outgoing messages contain `id`, `sender` set to FreeShow, `direction` set to outgoing, `text` and `timestamp` in Unix milliseconds. Responses contain `messageId`, the original `sender`, the selected `value` and `timestamp`.
- A REST request with options waits up to 60 seconds for the selected response. Expired or discarded prompts return `messageId` and `status` set to `timeout` or `cancelled`. One REST prompt can wait at a time. Additional waiting requests get HTTP 429. Ordinary commands remain available.
- The session keeps the most recent 80 entries. Text accepts 2,048 UTF-8 bytes and 12 lines. Sender names accept 80 bytes. Up to eight distinct choices of 96 bytes each are allowed. IDs must be unique within retained history and contain at most 128 ASCII letters, numbers, dots, colons, underscores or hyphens. Send at most one incoming message per 150 ms across clients. Each socket has 16 outgoing chat slots. The operator sees how many clients accepted an item into their queue. Delivery is best effort.
- Operator lock and Edit mode prevent incoming messages. Chat fields cannot supply callbacks, metadata, client identifiers or actions. The server does not contact external services.

## Boundaries

- Operator lock and Edit mode block transport changes. An API client cannot release a local operator lock. Requests waiting more than 1.2 seconds for the desk expire.
- Limits include 8 KiB per input message, 512 KiB per query reply and 64 KiB per event. Subscriptions coalesce missed intervals and retain only the latest sent value per topic.
- The API exposes the active project, compiled arrangements and selected metadata. Clients can also list saved project names and open editable copies. Project changes are undoable. Saved shelf snapshots stay unchanged. It omits private presenter notes, full action configurations, playlist file lists and arbitrary file reads. Project deletion, arbitrary show editing, stored action execution, opening cameras or screens for capture, unreviewed microphone and recording access, starting the built-in broadcaster, launching programs and third-party callbacks are unavailable.
- The native LAN remote is independently enabled. Its session link allows basic presentation controls, group navigation, text and background visibility, and clear. It does not grant access to the loopback API. Use it on trusted private networks.


## FreeShow Remote event format

The opt-in local API accepts the upstream `REMOTE` Socket.IO event over Engine.IO 4 WebSocket transport on loopback. This is a native client protocol. The application does not serve HTML or accept browser origins or HTTP polling.

1. Open a fresh Socket.IO connection without connection auth. Use the namespace socket ID from the `40` reply for the `id` in each event.
2. Send `REMOTE` with `{"id":"<socket id>","channel":"PASSWORD","data":null}`. Expect a password challenge. Respond with channel `ACCESS` and the API password as the string data value. Never put it in the URL. Keep the connection on the local computer.
3. After `ACCESS`, the server supplies filtered `SHOWS`, `PROJECTS`, `PROJECT`, `OUT_DATA` and `OUT` messages. Query a show with `SHOW` and a show ID. Passing null to `OUT` requests a refresh. The server polls output state every 450 ms and sends changes. Large documents remain subject to the API response limits.
4. Send `API:next_slide` or `API:previous_slide` with null data. To take a specific occurrence send `OUT` with `{"id":"<show id>","layout":"<layout id>","index":0}`. Both this form and `API:index_select_slide` in a Remote event use **zero-based** indexes. The independent API data event and REST use one-based indexes for this action. Disabled slides are rejected. Sending `OUT` with string `clear` clears all output layers.

These clients have the permissions of the local API. The operator must still approve sensitive commands on the desk. Use a separate socket for the API data event and chat. Remote snapshots cover the current project and active layout. They omit source files, speaker notes and live image/video content. Receiving the right event names does not imply compatibility with all versions of the upstream tablet, stage or camera clients.
