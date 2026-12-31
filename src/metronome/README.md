# Metronome

Open **Audio → Metronome**. One clock drives all visible beat strips across the operator, audience and stage windows. The highlighted number marks the current beat. The larger pink dot marks beat one. At rest, the dot sits in the middle and no beat is highlighted.

## Set the tempo

- Enter a whole number from 1 to 320 in the BPM field and choose **Set**. The small buttons change the tempo by 1 or 10 BPM.
- Choose **Tap** at least twice. The metronome takes the median of up to five recent intervals. A gap longer than three seconds begins a fresh measurement.
- Choose **Use show BPM** to read a BPM metadata field from the selected show. The button appears when a valid value exists.
- Choose 1 to 16 beats per bar. Changing the tempo or meter during playback restarts at beat one.
- Choose **Start visual** to start silently. Use **Save defaults** to remember the meter, tempo, click sound and levels for the current profile. Playback and audio permission are never saved.

## Put the pulse on a screen

Open **Edit**, choose **Metronome** among the live slide items and position the box. Use **Remove metronome** to delete it. In the stage designer choose **+ Metronome**, position the strip and save the layout. Stage-only strips remain off the audience output.

Adding a strip does not start the clock. A strip can appear in several slides while a single pulse runs continuously. **Start visual on this slide** links the current tempo and meter to the selected layout occurrence. **Use show BPM on slide** instead reads the show metadata when the slide goes live, with a fallback of 120 BPM. **Unlink** removes the standalone action while keeping the visible strip. Updating an existing standalone FreeShow action preserves its ID and unknown properties.

A supported slide action always starts the pulse silently, even if manual clicks had been playing. Disabled, delayed or conditional steps are not treated as immediate metronome starts. Composite actions with unsupported triggers and nested metronome macros are outside this implementation.

## Optional local clicks

**Play clicks on default device** restarts from the downbeat on the operating system's default output. Check your audio routing first, since that device could feed your audience. No imported item can enable clicks or choose an audio file. Metal and Wood are generated locally. Custom sample files and individual click bus routing are unavailable.

The percentages control the downbeat and other beats independently. Set either to zero for silence on those beats. **Mute clicks** keeps the visual pulse running. **Stop**, the **Stop** badge near the menu, **Clear audio** and **Clear all** stop both. Device failure leaves the visual clock running with a warning. The application estimates visual timing from audio callbacks. Physical output latency varies by device.

## Verification

Run `cargo test metronome::` for file round-tripping, guarded triggers, metadata, link preservation, tap timing, downbeat and sweep boundaries, click configuration and sample-accurate synthesis. The stage round-trip test includes this item. The desktop operator exercise adds a slide strip, starts a visual pulse, changes the tempo, links and presents a cue, checks that no audio stream opened, then clears and removes the item. These tests do not play audio through a physical device.
