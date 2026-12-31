# Stage designer

Use **Stage** to prepare a confidence monitor for presenters. Choose the stage monitor in output settings, then use **Open stage window**. The audience and stage can be on different displays.

Choose **Confidence** or **Side by side** to create a layout. Select a box on the canvas or in **Layers**, then drag it to move it. Drag the lower-right handle to resize. **Snap 20 px** uses the design grid. **Back** and **Forward** move the selected layer through the stacking order. Use **Hide** to keep the box in the layout without drawing it. **Undo** and **Redo** work on the draft.

Editing a draft leaves the live stage window on its previous layout. **Save & use** updates the stage without taking another slide. **Cancel** discards the draft. Export a draft or a saved layout as a FreeShow `.fsstage` file.

## Slide previews

- **Slide offset** counts enabled slides relative to the live cue. Use −1 for the previous slide, 0 for the current slide or +2 for the slide after next. There is no wrap at either end of a show.
- **Text box** selects one text item. Use **All** to combine multiple boxes. **Invert boxes** reverses their order. Items bound only to other outputs stay hidden.
- **Lines** limits the beginning of an upcoming slide or the end of a previous slide. Use **All** for the full slide.
- **Keep style** uses the original item positions and text formatting. **Include media** adds the slide background. The current slide can use a playing video or camera. Other offsets use available still images. Chord rendering takes priority over original formatting when enabled.
- **Fit text** shrinks the font if necessary. **Fixed size** keeps the selected font size and clips overflow. Use **Box color** for contrast and **Labels** for stage-only captions.
- **Progress** cycles through numbers, a bar, groups and project items. Group mode supports initials and child progress. Project mode can show names or metadata. Long lists follow the current item.
- **Clock** cycles through seconds, hours and minutes, analog and date views. Imported custom formats use the native clock renderer. **Timer** can follow the current timer automatically or bind to a named timer.
- Text boxes accept [dynamic fields](../dynamic/README.md). Use **Copy field** in [Variables](../variables/README.md) to place a live project value into a label.

## File compatibility

The editor uses a 1920 × 1080 workspace. Imported pixel coordinates scale to the workspace and percentage coordinates remain relative to the canvas. A layout contains up to 64 items. There can be up to 128 layouts. Display-only import supports slide text and notes, clocks, timers, trackers, current output, variable links and text fields. Unsupported item types cause an import error. Imported actions, scripts, passwords, flash triggers and access controls are not part of the exported layout. Keep original files for use with other FreeShow features.
