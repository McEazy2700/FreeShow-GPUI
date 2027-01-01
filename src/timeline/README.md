# Timeline

Open **Functions → Timeline**. Choose a project, show or slide timeline. Edits use the same undo history and autosave as show edits. A project timeline travels with the exported project. Show timelines belong to a specific layout, and slide keyframes belong to the slide itself.

- Enter seconds such as `3.25` or a timecode such as `00:00:03;25`. **Seek** positions the playhead for the next play. Drag an event onto the ruler to snap to a tick. To place it precisely, enter a time and choose **Move** or **Copy** on its row.
- In **Show**, enter a slide number and choose **+ Slide**. For a slide with click or line reveals, entering `3:2` starts slide 3 at reveal step 2. **+ All slides** inserts enabled slides at a regular interval. **Record** captures the selected slide immediately, then records each take and each click or line reveal while you advance. Going back to the preceding slide captures its final reveal as one take. Playback of consecutive reveals keeps the slide’s timers and media running. Ending the recording leaves the events in the timeline. Undo reverses the entire recording in one step.
- In **Project**, enter the number of a loaded project item and choose **+ Show**. Playback expands that show's active layout timeline. A show with no timeline starts on its first enabled slide.
- For audio and video, first import the file into the project. Enter its position in the audio or media list, starting at 1. An imported timeline referencing an unavailable file will report an error. Use local files. In Show or Project, enter **Seconds** and choose **Length** on a clip to set its playback duration. Use zero for normal end-of-file playback.
- In **Slide**, enter one item number or a set such as `1,3`. Add two or more keyframes at different times for the same property and items. Play interpolates between these values using the stored Bézier handles or the default ease-in-out curve. Playback changes the live snapshot only.
- **Pause** preserves the current position. **Stop** rewinds and stops media started by the timeline. A manual take, output lock, clear-all, or leaving the timeline interrupts playback. **Loop** repeats after the final event and any playing media finish.

[Project timecode](../timecode/README.md) supports MIDI input and output.

Only supported commands are compiled. External programs, scripts, layered audio mixing and animation of arbitrary CSS properties are outside this implementation. Unknown event data remains in the document. Test imported timelines in rehearsal before live playback.

Run `cargo test timeline::` for model and rendering-state tests. The desktop operator scenario additionally exercises recording, pause and resume, timed playback, undo and lock behavior.

## Editing motion

In **Slide**, enter a time, layer numbers and a **Value**. Choose a property to add a keyframe. Repeating the same time, property and target list updates the value while retaining its ID, easing handles and extra fields. **Set** on a row replaces just that value. The **Seek** button and ruler ticks show the saved motion at that time in a local still preview. They do not send the preview to the audience or activate cameras or media. **Play** takes the selected slide live.

| Property | Value |
| --- | --- |
| left, top | Design pixels from −4000 to 4000 |
| width, height | Design pixels from 1 to 4000 |
| font-size | 1 to 400 pixels |
| rotate | Degrees, including negative angles and complete turns |
| opacity | 0 to 1, or a percentage such as `35%` |

Positions and dimensions also accept percentages relative to the 1920 × 1080 authoring canvas. Rotation uses native vector text and shape layers. Still images, live inputs, video, interactive buttons, scrolling text and widgets cannot be given moving rotation here. Unsupported glyphs and extensive text can fall back to ordinary text rendering.

Choose **Curve** on a keyframe to edit the segment to the next matching keyframe, or the preceding segment at the end of the track. Drag the gold outgoing handle or blue incoming handle. Horizontal travel represents progress from 0 to 1. Vertical travel ranges from −2 to 2, allowing overshoot. **Linear** centers both handles. Drag from the left or right of the shared handle to separate them. **Ease** restores FreeShow's default easing for this segment. **Apply curve** saves the two handles together. **Cancel** leaves the original curve intact. Imported keyframes use the first row's `easing.x2/y2` and the following row's `easing.x1/y1`.

## Actions on Show and Project timelines

Choose **Actions** to add slide navigation, clears, overlays and timers at the entered time. Numbered timers and overlays refer to the local list, starting at 1. The timeline stores their IDs. The first twelve names in each list are shown for reference. Show and Hide target a specific overlay. A missing reference requires review. Clearing a locked overlay is blocked.

Imported actions can include colon-suffixed trigger IDs, each with its own values. A `wait` trigger's `number` is in seconds. It delays subsequent triggers within that action only. Other rows keep their own timing. No waiting thread or deferred callback survives a stop. Seeking skips prior action triggers. Unsupported triggers, output-specific requests and conditional actions stop compilation before playback.

The editor respects project, layout, slide, linked-repeat and layer locks. Unknown event data is preserved. Use the isolated Xvfb test `src/timeline/desktop.py OUTPUT_DIR EXECUTABLE` to rehearse the preview, audience isolation, curve edit and undo with synthetic data.

## Slide animation during a show

A normal take now starts the slide's visual style track. The operator preview and audience windows use the same sampled positions. **Lock** freezes the live pose and **Unlock** resumes from it. A fresh take starts the new slide's animation. A single keyframe applies a fixed value without an animation timer. The output retains its current pose when a track reaches the end.

Under **Functions → Timeline → Slide** choose a playback speed. **−1×** runs in reverse, **Hold** freezes the current pose, and **1×** restores normal speed. Changing speed keeps the current position. Starting a slide in reverse begins at its end. A looping slide wraps in either direction. The speed is shared by normal takes and the Slide editor for this session. Show and Project event times, recording, external timecode, media playback, slide advance timers, and transition durations remain independent. Slide playback started explicitly with **Play** remains under the Timeline controls until it stops.

Automatic playback reads visual keyframes for left, top, width, height, font size, rotation and opacity. A missing item list targets the first item. Unsupported commands are ignored on an ordinary take. The track is skipped if a supported animation has invalid data, exceeds one day, or exceeds 10,000 keyframes or 256 item/property tracks. Imported data is preserved on disk.

See [Slide animation and transition commands](API.md) for local API controls, values and rendering limits.
