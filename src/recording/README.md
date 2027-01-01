# Recording from a local controller

Only the operator can choose an input, open an audience window for review, select a destination or allow a recording command. Enable the [local API](../api/README.md) and use a trusted authenticated client on the same computer. Keep the session password private. Any authenticated client can use the current permission.

## Authorize one command

1. Obtain permission from everyone whose voice, image or screen could be captured. Check the available space and choose a new file on a local drive outside synchronized folders.
2. Prepare a take using one workflow below. On the review screen, verify each setting and choose **Allow API start once**. This button appears only while the local API is running and the controls are unlocked.
3. Leave the review screen visible and send one command within 30 seconds. A request already in the queue when you gave permission will fail. To cancel, choose **Revoke API permission**, leave the page or lock the controls.
4. Check the top bar to confirm that capture actually started. You can now leave the page. The local **Stop** control remains available, including while locked. Stopping the API or locking the desk cancels unused permission and leaves an active capture running.
5. To stop from the controller, return to the relevant page, verify the active session and choose **Allow API stop once**. Send the stop command within 30 seconds. Wait for the local save confirmation before closing the app.

A start never grants a stop, and a stop applies only to the current capture. Changes to the selection, a new API session or another recording invalidate an earlier approval. After a failed command, review the settings and authorize again. Permissions are never saved in a project or preference file.

## Windows audience MP4

In **Settings → Record audience video**, choose an open audience output, its frame rate and a new MP4 filename. To include voices, first activate the intended microphone and select **Include microphone** before choosing the file. The [MP4 setup guide](../broadcast/README.md#include-a-microphone) covers audio rates, mute, pause and input loss. The API cannot open or replace an input for the MP4. Stage notes and system playback audio are excluded.

```json
{"action":"start_output_recording","id":"audience"}
```

```json
{"action":"stop_output_recording"}
```

The optional `id` must match the reviewed or active audience output. Use `get_outputs` for additional output IDs. Omit `id` to use the single local selection. Resizing, minimizing or closing the window can end the take. Stop the microphone separately after the MP4 finishes.

## Microphone without a file

Under **Live → Microphone**, scan, select the input and leave WAV recording and headphone monitoring off. Choose **Review and start…**. The local input has one controller ID, `main`. No device list or hardware identifier is published. An optional `name` is accepted as a display label and ignored. The API cannot choose a different device, start headphone monitoring or drive slide visualizers.

```json
{"action":"start_microphone","id":"main"}
```

```json
{"action":"stop_microphone","id":"main"}
```

Stopping this input silences any MP4 track using it. If a WAV file is active, use the WAV stop command.

## Microphone WAV

Under **Live → Microphone**, select the input, choose a new WAV filename and leave monitoring off. Choose **Review and start…**. Check the input and destination. The native recorder captures one microphone. FreeShow's separate playback mixer channels and multi-channel recording are unsupported here.

```json
{"action":"toggle_audio_recording","id":"main","value":true}
```

```json
{"action":"toggle_audio_recording","value":false}
```

The only accepted channel is `main`. It is also the default. Use an explicit boolean when possible. The strings `"true"` and `"false"` are accepted. Without `value`, a toggle can perform only the single locally approved operation. A stop ends the microphone and finalizes the WAV. See [microphone precautions](../microphone/README.md) for file limits, hardware checks and monitoring safety.

## Transport and testing

Use authenticated WebSockets or JSON POST. GET requests cannot control recording. A successful reply means the app accepted the command. Drivers and encoders start asynchronously. Check the desk for any error and verify the resulting file locally. The API accepts no filenames, URLs or recording settings and returns no private file paths or device names. Windows checks the destination drive. On Linux a mounted network folder may look local, so verify the chosen storage.

Tests exercise isolated loopback requests, synthetic microphone sessions, temporary files and the operator's audience selection without opening a real input. Rehearse the complete workflow with the intended devices before an event.
