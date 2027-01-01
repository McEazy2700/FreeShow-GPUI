# Timeline

Open **Functions → Timeline**. Choose a project, show or slide timeline. Edits use the same undo history and autosave as show edits. A project timeline travels with the exported project. Show timelines belong to a specific layout, and slide keyframes belong to the slide itself.

- Enter seconds such as `3.25` or a timecode such as `00:00:03;25`. **Seek** positions the playhead for the next play. Drag an event onto the ruler to snap to a tick. To place it precisely, enter a time and choose **Move** or **Copy** on its row.
- In **Show**, enter a slide number and choose **+ Slide**. **+ All slides** inserts enabled slides at a regular interval. **Record** captures the selected slide immediately, then records each take while you advance. Ending the recording leaves the events in the timeline. Undo reverses the entire recording in one step.
- In **Project**, enter the number of a loaded project item and choose **+ Show**. Playback expands that show's active layout timeline. A show with no timeline starts on its first enabled slide.
- For audio and video, first import the file into the project. Enter its position in the audio or media list, starting at 1. An imported timeline referencing an unavailable file will report an error. Use local files.
- In **Slide**, enter an item number and a pixel value. Add two or more keyframes at different times for left, top, width, height or font size. Play interpolates between these values using the stored Bézier handles or the default ease-in-out curve. Playback changes the live snapshot only.
- **Pause** preserves the current position. **Stop** rewinds and stops media started by the timeline. A manual take, output lock, clear-all, or leaving the timeline interrupts playback. **Loop** repeats after the final event and any playing media finish.

[Project timecode](../timecode/README.md) supports MIDI input and output.

Only supported commands are compiled. External programs, scripts, layered audio mixing, animation of arbitrary CSS properties and editing custom Bézier handles are outside this implementation. Unknown event data remains in the document. Test imported timelines in rehearsal before live playback.

Run `cargo test timeline::` for model and rendering-state tests. The desktop operator scenario additionally exercises recording, pause and resume, timed playback, undo and lock behavior.

## Slide animation during a show

A normal take now starts the slide's visual style track. The operator preview and audience windows use the same sampled positions. **Lock** freezes the live pose and **Unlock** resumes from it. A fresh take starts the new slide's animation. A single keyframe applies a fixed value without an animation timer. The output retains its current pose when a track reaches the end.

Under **Functions → Timeline → Slide** choose a playback speed. **−1×** runs in reverse, **Hold** freezes the current pose, and **1×** restores normal speed. Changing speed keeps the current position. Starting a slide in reverse begins at its end. A looping slide wraps in either direction. The speed is shared by normal takes and the Slide editor for this session. Show and Project event times, recording, external timecode, media playback, slide advance timers, and transition durations remain independent. Slide playback started explicitly with **Play** remains under the Timeline controls until it stops.

Automatic playback reads only visual keyframes for left, top, width, height and font size. A missing item list targets the first item. Unsupported commands are ignored on an ordinary take. The track is skipped if a supported animation has invalid data, exceeds one day, or exceeds 10,000 keyframes or 256 item/property tracks. Imported data is preserved on disk.

See [Slide animation and transition commands](API.md) for local API controls, values and rendering limits.
