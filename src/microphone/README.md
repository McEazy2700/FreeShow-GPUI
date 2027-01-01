# Live microphone

Open **Live → Microphone**. Scanning, capture, recording and monitoring each require an operator action. The app saves no microphone settings or permissions in shows, playlists or projects. A [local controller](../recording/README.md) can trigger one reviewed start or stop with a fresh operator approval. Imported actions cannot start the input.

## Set up a take

1. Choose **Scan audio devices**, then **Next input** if necessary. Check the input name. Use a microphone with a unique name and avoid loopback or desktop sources. Connect headphones and turn the volume down before considering monitoring.
2. For a level check, leave recording and monitoring off. Choose **Review and start… → Start meters**. Speak at the expected level and use the gain buttons to find a level with headroom. A rising clipped-sample count means you should reduce gain. **Stop** ends the level check. Each new session starts at 100% digital gain.
3. For a recording, get permission from the people being recorded. Choose **Choose new WAV…** and a new filename on a local drive with sufficient free space. Existing files are never replaced. Keep recordings outside shared and synchronized folders.
4. If you need to hear the microphone, select **Choose headphones…**. The output must have the same sample rate as the input. Verify that it really routes to your headphones. Speakers or an audio loop can cause dangerous feedback. The monitor signal is attenuated by approximately 18 dB. FreeShow cannot identify headphones or control your hardware volume.
5. Choose **Review and start…** and verify the microphone, filename and output before confirming. The session remains active while you change slides, lock the controls or switch panels. The header always offers **Stop**. Disabling monitoring leaves recording active. Starting monitoring again requires a new session.

## Controls and files

- Input gain ranges from 0% to 200%. The peak meters show levels after digital gain. **Mute** inserts silence into a recording. **Pause** omits time from the WAV file. In an [audience MP4](../broadcast/README.md#include-a-microphone), it records silence to preserve timing. Both silence monitoring while leaving the device open. Use **Stop** to release the input and finalize the file. Unlock before resuming, unmuting or adjusting gain.
- FreeShow records the first two channels of a multichannel input, or one channel for a mono input. The file is signed 16-bit PCM WAV at the device sample rate, from 8 to 192 kHz. Stereo at 48 kHz uses about 691 MB per hour. Start a new file before reaching the 4 GB RIFF limit, approximately six hours at that rate.
- Input, playback and recording queues are independent. When disk writing falls behind, FreeShow counts missing frames and replaces short gaps with silence. A gap longer than two seconds stops the recording. Monitor skips count discarded or stale audio. Hardware and driver losses may be invisible to these counters. Monitor playback can drift or drop frames when devices use different clocks.
- On input failure or a stalled callback, the app stops the session and attempts to finalize the WAV. Output failure disables monitoring. Check the file after any error or interrupted take. Header checkpoints limit damage from a process crash but cannot guarantee recovery after disk or power failure.
- No recording is automatically uploaded, added to the presentation, or routed into a remote session. Use a local folder. Windows rejects UNC paths and mapped network drives. On Linux, a mounted network filesystem can look like a local directory.

## Checks before use

Automated tests use synthetic samples and temporary files. They cover consent, channel selection, mute, pause, clipping, stale monitoring packets, queue loss, WAV timing, header updates and overwrite protection. They never open hardware. Rehearse with the actual OS, microphone, headphones and recording drive. Verify input permissions, monitor isolation, physical disconnect behavior and playback of a saved file before relying on the setup for an event.

For optional microphone-driven graphics, see [Audio visualizer slide items](../visualizer/README.md). Separate approval is required for each microphone session.
