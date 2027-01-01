# Native remote controller

Open the **Remote** window on the controlling computer, or start `freeshow-gpui --remote`. The default mode still accepts the session link from the GPUI presenting computer's LAN remote. That host chooses whether to share its slide list.

## Connect to FreeShow Remote

1. On the presenting computer, enable FreeShow's **Remote** service. Check its IP, port and password with the operator.
2. In the controller window select **Use FreeShow Remote**. Enter the numeric IP and port, for example `192.168.1.10:5510`. The standard FreeShow Remote port is 5510. For the GPUI compatibility service on this same computer, use its enabled loopback API port and credential.
3. Enter the password in the separate masked field if required, then select **Connect**. Use **Disconnect** to end the session. Select **Use LAN invite** to return to the default mode.

**Use only a trusted private network.** This mode uses the original service's unencrypted WebSocket transport. Anyone who can observe that traffic can read the password and slide contents. Use a dedicated password. The controller sends it only after the server asks, clears the input and its editing history on a connection attempt, and never stores it in preferences or logs. A failure requires a new connection. Commands are never retried automatically.

## During a presentation

The window shows text from the first active output, the slide number, group, and next enabled slide when the host provides them. **Slides** lists the active layout. Clicking an entry immediately takes that slide live. **Live** returns to the text view. Repeated groups retain their separate positions. Group navigation skips groups with no enabled slides.

| Control | Key | Host command |
| --- | --- | --- |
| Previous or Next | Left, Right or Space | `API:previous_slide` or `API:next_slide` |
| First or Last | Home or End | `OUT` with the show, layout and zero-based index |
| Previous group, next group, or slide list entry | Click | `OUT` with the selected position |
| Clear | F1 | `API:clear_all` clears the host's presentation layers |

The host controls its output lock. When the host reports a lock the controls become read-only. Some upstream versions omit the lock flag or ignore commands without an acknowledgement. Always verify the host output. A queued press expires after one second and is discarded if the received layout has changed. Changes still in flight at the host cannot be detected in advance.

## Compatibility and limits

- Socket.IO 4 with Engine.IO 4, the default namespace, direct WebSocket at `/socket.io/?EIO=4&transport=websocket`, and the `REMOTE` event. The client uses the namespace socket ID and handles `PASSWORD`, `ACCESS`, `ERROR`, `OUT`, `OUT_DATA` and `API:get_output`. A host without a password must still send `ACCESS`.
- Accepts loopback, RFC 1918 IPv4 and bracketed IPv6 unique-local addresses with an explicit port. Optional `http://` and `ws://` prefixes are accepted. Hostnames, public addresses, credentials in addresses, non-root paths, redirects, TLS, HTTP polling and automatic reconnection are unsupported.
- Text preview uses the supplied show and layout. Temporary scripture items can supply current and next text. Hidden or disabled text boxes, notes, thumbnails and media are omitted. The client never opens a received show, file, network location or remote script. It does not render backgrounds, apply styles, run actions or resolve dynamic fields from remote documents. The host may run its own normal presentation actions when a slide is taken.
- The active layout must have safe alphanumeric, hyphen or underscore IDs of at most 128 bytes. Messages are limited to 4 MiB and a layout to 5,000 slide occurrences. Text per slide is limited to 8 KiB, with a shared 2 MiB projection budget. Missing or unsupported layouts can leave just the number and transport controls available.
- The original service may send additional library and project data during connection. Those messages are ignored. Project editing, file browsing, mixer controls and layer visibility toggles are outside this mode. The separate GPUI LAN controller retains its text and media visibility buttons.

The `controller::freeshow::tests` suite uses a synthetic loopback Socket.IO host and fabricated slide documents. No live remote, operator credentials or media are required.
