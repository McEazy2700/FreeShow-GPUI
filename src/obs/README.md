# OBS Studio

1. In OBS Studio, open **Tools → WebSocket Server Settings**. Enable the WebSocket server and keep authentication enabled. **Show Connect Info** displays the port and password.
2. In FreeShow, open **Functions → OBS**. For OBS running on this computer, use `127.0.0.1:4455` or the configured port. Enter the server password and click **Connect**.
3. Under **Scenes**, **Program** changes the scene viewers see immediately. In Studio Mode use **Preview**, then **Transition to program** when ready. **Sources** shows the current program scene's items. **Audio mixer** controls supported inputs in one-decibel steps. The meters show approximate peaks.
4. A streaming, recording or recording-pause change requires a second confirmation within six seconds. Locking output or leaving the OBS panel cancels confirmation. The header indicator returns to the panel while connected.
5. **Disconnect** closes the control connection. It leaves OBS, its stream and any recordings running.

## Connection policy

The integration uses OBS WebSocket 5 JSON with RPC version 1. There is no automatic connection or reconnection. Passwords are used for the OBS challenge response and are never saved in the project or preferences. The client clears the field and its undo history on connection attempts. It never accepts credentials in a URL.

Plain WebSockets are restricted to loopback. For another machine use an authenticated TLS endpoint such as `wss://192.168.1.12:443`. Its certificate must be trusted by the operating system and cover that private IP address. Stock OBS installations serving plain WebSockets require a separate TLS endpoint for LAN use. There is no certificate bypass, redirect handling or public-server mode.

The client is designed for one connection, up to 512 scenes or source items per list and 128 input probes. It does not transfer camera or program screenshots. It does not start an output from an imported document, a presentation cue or a remote shortcut. A separately authorized local API client can request one specific output change as described below.

## Verification

The `obs::` tests use an ephemeral loopback server. They verify authentication, rejection handling, status and list queries, scene events, command authorization, stale responses and confirmation expiry. No actual broadcasts or recordings occur. The operator test checks lock behavior and password clearing without a connection. Rehearse against the intended OBS version and network before a live production.

## Local API

Only the operator at the desk can open the OBS connection. The [local FreeShow API](../api/README.md) adds optional controls for that connected OBS instance. Starting either connection alone gives clients no permission to control OBS. Permissions are held in memory for this API session.

1. Connect OBS in **Functions → OBS** and enable the local API under **Settings → FreeShow API**. Keep both passwords private.
2. In **Functions → OBS → Local API**, choose **Allow scene** for each Program scene the controller may select. Every authenticated client in this API session can put those scenes on air. Review the scenes first. An OBS scene may expose a camera, a microphone, or the desktop.
3. To delegate **one** livestream or recording operation, first select the intended Program scene. Choose the appropriate **Review** button. Verify the Program name and the effect on viewers or on disk. Choose **Allow once** within six seconds. Any authenticated client with this API password can use that exact command once in the next 60 seconds. Starting and stopping each require their own permission.
4. The header's **Revoke OBS** button immediately cancels outstanding permissions. Use **Revoke scene** to withdraw a single scene. Revocation cannot undo an operation already sent to OBS. Stop a live stream or recording in OBS or with the normal confirmed controls.

Use one request per authenticated WebSocket message or REST POST. The five commands that change OBS reject REST GET. An HTTP 204 or silent WebSocket success means the local bridge accepted the request. Check the OBS status at the desk for the actual result. A consumed one-use permission is not retried, even if OBS rejects the command.

```json
{"action":"get_obs_permissions"}
```

This local query returns a `scenes` array of approved names and an `output` field with the currently permitted command or `null`. It omits unapproved scenes, server addresses, sources, profile names, paths and credentials. Replace the example scene ID with an exact name from that array. Scene selection changes Program immediately, including when Studio Mode is active.

```json
{"action":"obs_set_scene","id":"House"}
```

The four output commands take no other fields. Send only the command reviewed at the desk.

```json
{"action":"obs_start_livestream"}
```

```json
{"action":"obs_stop_livestream"}
```

```json
{"action":"obs_start_recording"}
```

```json
{"action":"obs_stop_recording"}
```

The desk supports up to 64 individually approved scenes. Leaving the permissions tab cancels an unconfirmed review. A confirmed permission follows the same Program scene while the operator navigates. Scene switching through the API is suspended during an output review or permission. A Program change, an output transition, a stale status or an expired permission prevents using that output approval.

Locking output, entering Edit, disconnecting OBS, stopping the API or changing the OBS profile, scene collection or scene list revokes permissions. The worker checks the session again before sending queued commands and drops API commands that waited longer than one second. An API client cannot connect to another OBS server, approve its own request, provide a stream key or recording path, pause recording or change a source or audio device.

Tests use a temporary authenticated loopback peer with synthetic scenes and simulated output state. No OBS installation, encoder, stream destination or actual recording is involved.
