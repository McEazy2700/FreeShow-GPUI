# Camera boxes

Add a picture-in-picture view to a slide without changing its background color or static image.

1. In **Edit**, scroll to **Camera box** below the chart controls. Add a box and choose a position. **Contain** keeps the whole picture, **Cover** fills the box and may trim the edges, and **Fill** stretches the picture. The trash button removes the box. Undo also works for these edits.
2. Present that slide. The box is transparent until a camera is taken live. A border or fill saved in the show stays visible.
3. Open **Functions → Camera**. Scan for local devices, select the camera, and start a private preview. Check the selected source and the number of boxes. **Take to boxes** sends the next fresh frame to every compatible camera box on the current slide. **Take live** remains the full background control. Either take replaces the previous video source.
4. **Stop camera**, emergency stop, **Clear Media**, **Clear All**, and taking another slide end the box feed. Taking the same slide again also ends it. Locking the output cancels a pending take. Emergency stop remains available while locked.

## Compatibility and privacy

FreeShow files can contain a legacy camera item or an input media item whose device type is camera. Import keeps device metadata for round trips. Device identifiers and names from a file are never used to scan, select or open hardware. New boxes contain no saved device identifier. A camera starts only from the local operator's camera panel. The preview frame never reaches the audience. Capture uses the existing video-only pipeline.

One local camera can fill multiple boxes on a slide. Clip and PowerPoint-style crop percentages are supported. Boxes with malformed crops, flip transforms, filters or nonstandard blend modes keep their source data and stay empty. Screen, window, NDI, OMT, Blackmagic and VDO inputs never receive camera frames. Stage displays, editor thumbnails and overlay items do not receive this route. Audience styles that hide media also suppress boxes. A show that depends on several independent devices needs a different setup.

## Verification

The operator test covers creation, placement, undo, private preview, lock cancellation, a fresh frame, emergency stop and retaking the slide. The Linux pixel test runs a dedicated GPUI process with synthetic colors, no camera hardware, and temporary settings. On an isolated 16:9 Xvfb display with a window manager and the dependencies of `scripts/visual.py`, set `FREESHOW_TEST_DISPLAY` to the isolated display and run `/usr/bin/python3 scripts/camera_item.py /tmp/camera-proof`. To reuse a compiled test executable, append its path. Inspect the three audience PNGs in the output folder. They cover preview isolation, normal and cropped camera placement, the inactive screen input and clearing media. Rehearse on the actual device before production use.
