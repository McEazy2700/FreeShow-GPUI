# Crop an image on a slide

In **Media**, choose **+ Item** below a photo to add it to the selected slide. Clicking the large thumbnail assigns a background. Cropping applies to image items, including pictures in an imported FreeShow show.

1. Shift-click the slide to edit privately. Click an image on the canvas to select it. Drag it to move it, or use the pink handle to resize it.
2. In the **Position** panel, **Clip** hides edges while leaving the visible content in its original location. **Zoom** enlarges the source behind a fixed box. Both modes use the same edge percentages.
3. Adjust each edge by one or five percentage points. Opposite edges can hide at most 99% of a dimension. **Contain**, **Cover** and **Fill** change the picture's fit inside the source box.
4. **Reset** clears the crop while keeping the box and fit. The trash icon removes the image item from the slide. Undo can reverse either edit. Neither operation changes the original image file.
5. Take the slide again to send the updated image to the audience. A change to a linked slide appears in each occurrence.

An unreadable crop hides the picture in the renderer. Inspect the original privately before resetting it. The editable show, packed project and PowerPoint export retain the underlying image or a link to it. **Cropping does not redact sensitive content.** Use a separate image with sensitive pixels removed before sharing a document.

![Six views of the same image on the native audience output](crop.png)

The X11 test in `scripts/crop.py` imports a generated color grid and inspects 96 positions in the audience window. A second slide verifies that invalid rectangles reveal no source pixels. Use an isolated Xvfb display with a window manager and the tools listed in `scripts/visual.py`. Set `FREESHOW_TEST_DISPLAY` to that display, then run `/usr/bin/python3 scripts/crop.py OUTPUT_DIR target/debug/freeshow-gpui`.
