# OBS Studio

1. In OBS Studio, open **Tools → WebSocket Server Settings**. Enable the WebSocket server and keep authentication enabled. **Show Connect Info** displays the port and password.
2. In FreeShow, open **Functions → OBS**. For OBS running on this computer, use `127.0.0.1:4455` or the configured port. Enter the server password and click **Connect**.
3. Under **Scenes**, **Program** changes the scene viewers see immediately. In Studio Mode use **Preview**, then **Transition to program** when ready. **Sources** shows the current program scene's items. **Audio mixer** controls supported inputs in one-decibel steps. The meters show approximate peaks.
4. A streaming, recording or recording-pause change requires a second confirmation within six seconds. Locking output or leaving the OBS panel cancels confirmation. The header indicator returns to the panel while connected.
5. **Disconnect** closes the control connection. It leaves OBS, its stream and any recordings running.

## Connection policy

The integration uses OBS WebSocket 5 JSON with RPC version 1. There is no automatic connection or reconnection. Passwords are used for the OBS challenge response and are never saved in the project or preferences. The client clears the field and its undo history on connection attempts. It never accepts credentials in a URL.

Plain WebSockets are restricted to loopback. For another machine use an authenticated TLS endpoint such as `wss://192.168.1.12:443`. Its certificate must be trusted by the operating system and cover that private IP address. Stock OBS installations serving plain WebSockets require a separate TLS endpoint for LAN use. There is no certificate bypass, redirect handling or public-server mode.

The client is designed for one connection, up to 512 scenes or source items per list and 128 input probes. It does not transfer camera or program screenshots. It does not start an output from an imported document, a presentation cue or a remote shortcut.

## Verification

The `obs::` tests use an ephemeral loopback server. They verify authentication, rejection handling, status and list queries, scene events, command authorization, stale responses and confirmation expiry. No actual broadcasts or recordings occur. The operator test checks lock behavior and password clearing without a connection. Rehearse against the intended OBS version and network before a live production.
