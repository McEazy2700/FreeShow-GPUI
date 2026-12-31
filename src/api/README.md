# Local FreeShow API

## Connection

Open **Settings → FreeShow API**, copy the session password and enable WebSockets or WebSockets + REST. The server binds to IPv4 loopback and accepts up to four connections. Keep the password private. An authenticated client can read show content and control live outputs, including taking slides with linked media. Stopping the API disconnects clients and discards their subscriptions.

- Raw WebSockets use `ws://127.0.0.1:5505/` by default. Include an HTTP `Authorization` header with a Bearer token in the upgrade request.
- Socket.IO clients use Engine.IO 4 with WebSocket transport and a `password` field in connection auth. Send and receive objects on the `data` event.
- Optional REST accepts JSON POST requests to `/` and GET requests with `action` and optional JSON-encoded `data` parameters. Use a Bearer token or an `X-API-Key` header. The separate REST port defaults to 5506. Browser origins, URL credentials and callback URLs are unsupported.

Send one JSON object per request. Successful control commands are silent over WebSockets and return HTTP 204 over REST. Queries return an object with `action` and `data`. A command index starts at 1. Response indices start at 0. Cue `number` starts at 1.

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
| Project transport | `next_project_item`, `previous_project_item`, `index_select_project_item`, `name_start_project_item`, `id_select_show`, `name_select_show`, `start_show` |
| Cue transport | `first_slide`, `last_slide`, `next_slide`, `previous_slide`, `random_slide`, `next_group`, `previous_group`, `id_select_group`, `index_select_slide`, `id_select_slide`, `name_select_slide` |
| Audience feedback | `get_state`, `get_output`, `get_cleared`, `get_live_cue`, `get_next_cue`, `get_selected_cue`, `get_output_slide_text`, `get_output_group_name` |
| Variables | `get_variables`, `get_variable`, `get_dynamic_value` and one-shot `isVariable` requests |
| Outputs | `lock_output`, `toggle_output_windows`, `toggle_output` with ID `audience` or `stage`, `restore_output`, `clear_all`, `clear_slide`, `clear_overlays`, `clear_background`, `clear_audio`, `clear_next_timer`, `clear_drawing` |
| Overlays | `get_overlays`, `id_select_overlay`, `name_select_overlay`, `index_select_overlay`, `clear_overlay` |
| Timers | `get_timers`, `id_start_timer`, `name_start_timer`, `id_pause_timer`, `name_pause_timer`, `id_stop_timer`, `name_stop_timer`, `pause_timers`, `stop_timers`, `timer_seekto`, `timer_seek_add`, `set_next_slide_timer` |
| Video | `toggle_playing_media`, `pause_video`, `resume_video`, `toggle_media_loop`, `toggle_media_mute`, `video_seekto`, `get_media_loop_state`, `get_playing_video_state` |
| Audio | `pause_audio`, `resume_audio`, `stop_audio`, `audio_seekto`, `mute`, `change_volume`, `get_playing_audio_data`, `get_playing_audio_state` |
| Playlists | `get_playlists`, `get_playlist`, `playlist_next`, `playlist_previous` |

Both media types expose `get_playing_audio_time`, `get_playing_audio_duration` and `get_playing_audio_time_left` with matching `video` variants. Times are in seconds. Select an active audio channel with `channelId` set to `main`, `deck_a` or `deck_b`. The default is main audio or the first playing deck. Playlist navigation operates only on running decks. Volume accepts normalized gain from 0 to 1, percentages above 1 through 100, or −96 to 0 dB with `useDB` set to true.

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

## Boundaries

- Operator lock and Edit mode block transport changes. An API client cannot release a local operator lock. Requests waiting more than 1.2 seconds for the desk expire.
- Limits include 8 KiB per input message, 512 KiB per query reply and 64 KiB per event. Subscriptions coalesce missed intervals and retain only the latest sent value per topic.
- The API exposes the active project, compiled arrangements and selected metadata. It omits private presenter notes, full action configurations, playlist file lists and arbitrary file reads. Project mutation, stored action execution, camera and screen startup, recording, broadcasting, chat, launching programs and third-party callbacks are unavailable.
- The native LAN remote is independently enabled. Its session link allows basic presentation controls, group navigation, text and background visibility, and clear. It does not grant access to the loopback API. Use it on trusted private networks.
