# Spotify desktop controls on Windows

1. If you want to allow one local API command, start FreeShow API from Settings first.
2. Open **Settings → Spotify desktop** and choose **Scan Windows sessions**. Windows must expose a Spotify desktop media session. Close duplicate sessions before scanning.
3. Check the source and playback state. Choose **Select this session** only when you recognize it. The time shown comes from Windows and may be delayed or absent.
4. Use the available transport buttons. **Disconnect** cancels pending work and releases the selection. Leaving the page, locking the desk or closing FreeShow also disconnects. Disconnecting does not stop audio that is already playing. A new or replaced session requires a fresh scan and selection.

FreeShow sends commands to the selected Windows media session. It does not start the Spotify application, log in, use Spotify Web API or request track metadata, artwork or audio. No transport setting or approval is saved in a show. Windows session identities are application-provided. Select only trusted local software. The desktop application's own account or device routing is outside FreeShow's control.

## Fade and pause

**Fade & pause** requires playback and one identifiable active, single-process Windows mixer session for Spotify.exe. It checks local audio session process names only when a fade is requested. FreeShow gradually reduces that session's mixer level over three seconds, requests Pause, waits half a second and restores the original level. It never changes the main Windows volume or mute switch. If no unique eligible session is available, use **Pause** instead.

A mixer change detected during the fade is respected. Cancellation or a failed pause triggers an immediate restore attempt. Device loss, process termination or a Windows mixer error can prevent restoration. Check Windows Volume mixer if playback sounds quiet after an interruption.

## Single-use local API commands

While the desk is unlocked, select an action in **Review a local API request**, verify it and click **Allow once**. A subsequent authenticated WebSocket or REST POST request may send that exact action once during the next 30 seconds. For example, send the following authenticated payload to pause.

```json
{"action":"spotify_pause"}
```

The supported actions are `spotify_play`, `spotify_pause`, `spotify_previous`, `spotify_next` and `spotify_fade_out`. No additional fields, media references or target selectors are accepted. Any authenticated local client can consume the approval. A mismatched transport action also consumes it. Use **Revoke** to cancel. A local command, disconnection, session loss or restarting the API invalidates approval. API acceptance queues one command. Check the native panel for the Windows result.

## Test coverage and limits

Tests use synthetic identities, an in-memory mixer, a bounded message queue and parsed JSON. They cover duplicate and replaced sessions, action permissions, unsupported metadata or targets, cancellation, rejected pause, external volume edits and restoration. Tests do not enumerate devices or access Spotify. A Windows compile check cannot verify actual session exposure, playback, device routing or driver behavior. Browser playback, remote device selection, account integration and track browsing are outside this feature.
