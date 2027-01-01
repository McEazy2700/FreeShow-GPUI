# MIDI output review

Open **Settings → MIDI and OSC**. Use **Scan devices**, **Cycle** and **Connect** on the operator desk. A show or API client cannot open a port. Input and output are independent, and each starts disconnected. Check the destination before sending. MIDI can operate lighting, audio and other external equipment.

## Local controls

Enter one message under **MIDI output**. Channels are 1–16. Numbers, controller values and velocities are 0–127. The preview shows the channel, meaning and MIDI bytes in hexadecimal. **Test now** sends to the connected device immediately. **Save to slide** stores a local mapping for the current show, layout and slide occurrence. Saved local messages play on matching takes while an output is connected, including takes initiated by automation or another controller. Check previously saved mappings before connecting an output.

| Message | Meaning | Bytes |
| --- | --- | --- |
| `control 16 19 127` | Controller 19 on channel 16 | `BF 13 7F` |
| `noteon 1 36 100` | Note on | `90 24 64` |
| `noteoff 1 36 0` | Note release | `80 24 00` |
| `program 2 4` | Program change, local only | `C1 04` |

A note-on with zero velocity is a release. **Notes off** sends individual releases for tracked channel and note pairs. A failed release remains tracked for a retry while connected. Disconnecting also attempts to release notes. This does not reset sustain, undo controller changes or guarantee that a physical receiver acted on the message.

### Incoming MIDI

**MIDI • Any value** learns the channel and number regardless of velocity or controller value. Select **MIDI • Exact value** before learning to distinguish a press from a release or map separate velocity values. Exact matches have priority over wildcard mappings. Zero is a real value, including for a pedal sending a control change. Existing maps keep wildcard behavior. Program changes have no second data byte. See [preset notes and mapping order](../../docs/controls.md).

### Imported slides

Select the intended slide and connect the output named by its FreeShow `actions.sendMidi` entry. The app reads embedded MIDI objects and references into the show’s `midi` table, including child occurrences. For a matching enabled cue, choose **Review cue…**, check the destination and message, and select **Arm imported cue**. Each subsequent take of that exact occurrence can send the reviewed message. An identical local and imported message is sent once. A different locally assigned message still runs.

Leaving Settings keeps an armed imported cue available. **Disarm all**, locking or disconnecting removes the grants. Another document with identical public IDs cannot use the grant. Opening another copy or changing the underlying show can require another review. MIDI and OSC input-triggered takes suppress outgoing cue messages to avoid immediate feedback. A separate editor, project or API request cannot grant permissions.

## Local API

1. Enable the authenticated [local API](../api/README.md). Keep its password private.
2. Connect the output under **Settings → MIDI and OSC** and enter a single message under **MIDI output**. You can use the API without saving the message to a slide.
3. Choose **Review API send…**. Verify the message bytes and output. Choose **Allow API send once** and keep the controls page open. Any authenticated local client can use that grant for one matching request within 30 seconds.
4. Send the request over WebSocket or JSON POST. GET is disabled. Check the operator status. A successful POST returns HTTP 204, and a successful WebSocket command is silent.

For `control 16 19 127`, send the following request.

```json
{"action":"send_midi","type":"control","values":{"channel":16,"controller":19,"value":127}}
```

The optional `output` field must exactly match the connected port’s display name. It cannot select another device. The following example assumes a locally reviewed `noteoff 1 36 0` on a port named Mock.

```json
{"action":"send_midi","type":"noteoff","output":"Mock","values":{"channel":1,"note":36,"velocity":0}}
```

**Revoke**, leaving the controls page, editing the message, changing connections, locking or stopping the API invalidates the permission. A parsed attempt with different values, a mismatched port, a stale queue time or a driver error consumes the grant. Review again before retrying. A grant is never stored on disk. Device names and available ports are not published to clients.

The API supports `noteon`, `noteoff` and `control`. Omitting the type selects `noteon`. Supply all three integer values explicitly. Templates, dynamic defaults, arbitrary packets, SysEx, program changes, device discovery and MIDI emitter definitions are unavailable through this API. Use separate direct commands for note-on and release.

## Verification

The control crate tests serialize channel messages through a memory writer, validate bounds, exercise exact and wildcard routing, and simulate failed sends and release retries. The operator exercise uses a disposable authenticated loopback listener, GPUI controls and an in-memory output. It checks stale requests, approval changes, replays, lock and page transitions, imported cue identity and disconnect releases. These checks do not open MIDI hardware. Verify the driver, actual device and the equipment’s response in a controlled rehearsal.
