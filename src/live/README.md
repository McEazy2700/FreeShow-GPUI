# Live Camera

Choose **Functions → Camera**. The camera is off at launch. Opening a project, recalling a slide and restoring a session cannot start capture.

1. **Scan** lists local video devices. Choose **Next device** to cycle through the list.
2. **Start preview** opens only the selected video stream. This is an operator preview. It does not replace the current background. Microphone capture is disabled.
3. Check the image, lens position and lighting, then click **Take live**. The next fresh frame replaces the video background. Existing text and overlays stay visible. The audience background fills the display and may crop a non-widescreen image.
4. Use **Stop camera** or the persistent stop control on the top bar to release capture. Stopping is available even with output lock enabled. A private preview closes when leaving the camera page. A live camera stays active behind slide text until stopped, cleared or replaced.

Windows uses the system MediaCapture API. If preview fails, check **Settings → Privacy & security → Camera** and allow desktop apps to use the camera. On Linux, the device must be accessible through Video4Linux and the GStreamer base and good plugins. Some hardware exposes several devices, including metadata-only nodes. Choose another device if the selected node returns no image.

The worker publishes only the latest frame and samples up to about 30 frames per second. Video is capped at 1280 × 720. No frame is recorded to disk. Use **Take to boxes** for [positioned camera items](../camera_item/README.md) on the current slide. A saved camera identifier never starts a device.

Run `cargo test -p freeshow-media camera::` for worker and frame validation. Linux also exercises generated color bars through GStreamer. The operator test injects synthetic images to verify preview isolation, lock and stop. Rehearse with the actual camera before a live event.

For a one-time controller take to a single reviewed audience window, see [Local API video permissions](API.md).
