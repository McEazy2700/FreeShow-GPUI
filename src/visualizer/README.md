# Audio visualizer slide items

1. In **Edit** choose **Add visualizer**. New items start behind lyrics. Click the style name to cycle through Lines, Particles, Kaleidoscope, Aurora, Horizon, Orbit and Soft spectrum. The first three stay transparent without a signal. The other four have a gently moving background at zero input and offer Ocean, Violet, Ember and Forest palettes.
2. Choose **Full** or **Lower** for a starting position. Use the arrows and adjacent size buttons to position a smaller item. The number beside **Lower** controls padding for line spacing, particle size or kaleidoscope weight. Choose a swatch for the accent color or **Auto** for the style default.
3. Open **Microphone**. Choose **Scan audio devices** and check the input. To use levels alone leave recording and monitoring off, then choose **Review and start… → Start meters**. A recording or monitoring session can also supply levels.
4. Choose **Drive slide visualizers…**, read the warning and choose **Enable slide visualizers**. This lets every visualizer on the computer respond to the selected microphone, including imported slides, previews, audience windows and any broadcasts of those windows. Levels can reveal speech timing. Enabling visuals does not route audio to the audience or start recording.
5. Return to **Microphone** to select **Visualizers off**. **Mute** and **Pause** suppress the signal until resumed. **Stop** closes the microphone and revokes approval. Each new microphone session needs fresh approval. Shows and remote commands cannot grant it.

## Compatibility and limits

The editor reads and writes the FreeShow `visualizer` item, including nested `type`, `palette`, `padding` and `color`. Editing preserves unknown settings. Imported CSS bounds determine placement. The editor uses a 1920 × 1080 coordinate space and permits adding up to twelve visualizers per slide. Native GPUI paths, gradients and layered glows approximate the browser artwork. Particle motion and shading differ from the original canvas. Only the explicitly selected microphone supplies levels. There is no automatic playlist, system audio or movie analysis.

A nonblocking capture tap retains at most 256 frames from the first two channels after gain. The display thread applies a Hann window, computes a 256-point FFT per channel and combines power across channels to avoid phase cancellation. Visible windows share one 128-bin result, updated at most about 32 times per second. Late or missing audio returns zero levels. Neither the graphics nor the show store microphone samples.

Run `cargo test -p freeshow-gpui visualizer` and `cargo test -p freeshow-gpui microphone`. These tests use synthetic input and inspect drawing commands. They do not access hardware or compare GPU screenshots.
