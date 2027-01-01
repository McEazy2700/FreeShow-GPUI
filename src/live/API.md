# Take a reviewed video preview live

A trusted [local controller](../api/README.md) can put an existing private preview on one open audience output. Only the operator can scan, open a device, choose a window or connect to a network sender. The API sends no preview images, camera names, window titles, network addresses or hardware IDs. Use these commands only with permission from the people whose images or screens may be shown.

## Review the destination

1. Enable the local API. Open the intended audience output and show its media background. Clear active scenes before taking a preview.
2. Open **Live → Sources and preview** and start a private preview using the [camera](README.md), Windows monitor or [application window](WINDOWS.md), or [NDI video input](ndi/README.md). Check the moving image. Hide notifications and private material. Keep FreeShow and output windows off a shared monitor.
3. Choose **Review API take…** beside the destination. Confirm the output and **Allow API take once**. Anyone with this API session's credentials can trigger that take within 30 seconds. New frames will appear in any recording or broadcast of that output.
4. Keep the preview open and unlocked while the controller issues the command. Use **Revoke API take** to cancel. Leaving the page, locking, closing the selected output, restarting the API or changing the preview cancels unused approval. A command queued before approval cannot take the preview live.
5. Wait for the live indicator and verify the audience output. The camera panel shows the routed video. The master preview and other outputs retain their original backgrounds. Once on air, the feed continues across pages and API disconnects. Use **Stop** in the header to end capture, including while locked.

Only the reviewed window receives the video. Reopening an output does not restore the route. Hiding the background, activating a scene, replacing the source or closing the destination ends this take. Local **Take live** remains the normal program-wide action.

## Controller messages

Query the current permission using an authenticated WebSocket or REST connection.

```json
{"action":"get_live_source_permissions"}
```

The response's `data` is empty without an active approval. Otherwise it contains one ready-to-send command. Send this exact object as a WebSocket message or JSON POST. Examples below use placeholder IDs. Each grant has a new opaque ID.

```json
{"action":"start_camera","id":"02020202020202020202020202020202","outputId":"audience"}
```

```json
{"action":"start_screen","id":"03030303030303030303030303030303","outputId":"audience"}
```

```json
{"action":"show_live_source","type":"ndi","id":"04040404040404040404040404040404","outputId":"audience"}
```

- Each take requires its matching action and approval ID. Omit `outputId` to use the locally reviewed destination or supply its exact ID. A failed attempt may spend the permission. Review again before retrying.
- `start_camera` and `start_screen` accept an optional short display label in `name`, which is ignored. The API cannot select a device or use a camera group. A screen command can take a reviewed monitor or application window.
- `show_live_source` requires explicit `"type":"ndi"`. The native backend supports NDI input on Windows x64. OMT is unsupported. A client cannot start network discovery or open a stream.
- A successful command starts waiting for a fresh frame. Old preview frames are discarded. If no new frame arrives within six seconds, the pending take is canceled. No audio input is opened.

## Verification

The operator scenario injects synthetic frames and checks the audience and stage windows, original background, stop, lock, stale grant, replay and pre-take isolation. Separate tests cover request validation and authenticated loopback transport. No automated test for these commands opens a camera, captures the desktop or contacts a network video sender. Rehearse your exact hardware and display configuration before use.
