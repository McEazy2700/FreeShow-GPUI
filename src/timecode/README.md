# Project timecode

Open **Functions → Timeline → Project**. Stop local playback, then choose **Timecode**. Select a mode, scan for devices, choose a port and arm it. Arming is local to this session. Neither importing a project nor reopening the application starts a connection.

The red strip above the timeline identifies the active device. **Stop & disarm** closes the port and rewinds the timeline. Leaving Timeline, switching scope or locking the output also closes the port. Use a dedicated port if a device cannot be shared with the Controls panel.

## Receive

Arm only when the project is ready to run live cues. The project follows the source position and ignores its local loop setting. A positive offset advances the project playhead. A negative offset adds preroll. Both directions support up to 60 seconds of adjustment.

- **Receive MTC** detects 24, 25, 29.97 drop-frame and 30 fps. Full-frame SysEx locates, then ordered forward quarter frames run the project. Reverse messages reposition without triggering cues.
- **MIDI clock** waits for Start or Continue before following timing pulses. Stop pauses the timeline. Set Song position BPM to the source tempo for Song Position Pointer jumps. The default is 120 BPM.
- **Receive LTC** requires an explicit **Enable microphone & arm** action. Connect source audio to channel 1 and choose the exact frame rate. The microphone indicator stays visible while the input is open. Only decoded timecode reaches the timeline. Audio is neither saved nor monitored. Two consecutive valid forward frames are required for lock.

If usable messages stop for 350 ms, the project and its media pause. The input stays armed and the microphone, when enabled, remains active until disarmed. Valid forward timecode can resume playback. Large jumps restore active slides and clips without replaying skipped automation. Test device latency and offset before going live.

## Send

Choose the frame rate, device and output mode. **Play** starts transmission and **Pause** suspends it. A positive offset advances the outgoing timestamp.

- **Send MTC** transmits full-frame position updates and four quarter-frame messages per frame from a dedicated scheduling thread.
- **Send LTC** sends a continuous timecode waveform through channel 1 of the selected audio device. **Use a dedicated line output disconnected from speakers and headphones.** Other channels in the timecode stream are silent. The system may mix other applications into the same device.

LTC uses the device's default sample rate between 32 and 192 kHz. Hardware, operating-system input permissions and drivers affect availability. Use a physical loopback during rehearsal to verify routing and latency.
