# Export a slide image

Select a cue and open **File → Export slide image**. Check the design, then use **Save PNG** to choose a new local file. The exported image is 1920 × 1080. This command will leave existing files unchanged. Changing the selection or editing the show requires a fresh preview.

The exporter reads the active layout on a worker. It draws solid colors, gradients, polygon and ellipse shapes, rotated text, text styles and local stills. It uses the vector glyph paths shared with rotated GPUI text. Hidden layers and stage notes are excluded. Live values, transitions, overlays and shadows are outside this still design. Fonts, line wrapping and borders may differ from a running output. Filtered media, timed items, reveals, camera items and video require a different slide. Private or disabled slides and visible private items block export.

## Cropped stills

Local PNG and JPEG items can use **Clip** or **PPT** cropping. Clip keeps the trimmed part in place. PPT fills the original frame with the retained region. Legacy nonzero crop offsets without a type use PPT. Rotation takes place around the pivot of the original item, including a custom `transform-origin`. The same native sampler handles program output and exported rotated images. It computes image fit inside the expanded media box before trimming. An enlarged edge only samples the retained side. A cropped JPEG uses the stored pixel orientation, as in the native presentation.

The worker checks local paths and rejects links, network drives, pictures larger than 48 MiB, dimensions over 16,384 pixels per side and more than 24 million source pixels. Consecutive crops of the same photo reuse one decoded source during the review. A changed file requires a new review. The preview, saved PNG and optional controller JPEG all come from the composed pixels. The original file remains unchanged and still contains the complete image.

A malformed crop, animated PNG, non-PNG/JPEG crop, unsupported transform, mask, filter, flip or blend blocks the review. The worker never substitutes the original untrimmed photo when rendering a crop fails. Use a static image and a simple rotation, or remove the effect before exporting. Cropping is a layout tool. For confidential original artwork use a separate source with sensitive regions removed.

## Controller access

Enable the local API and then use **Share JPEG via API** in the preview. This grants read access to the reviewed 960 × 540 image to all authenticated clients of the running local API. Stop sharing in the preview or stop the API to revoke it. Refresh also revokes it. Copies already downloaded by clients remain with those clients.

Send an authenticated POST request or a WebSocket message like the following.

```json
{"action":"get_slide_thumbnail","showId":"demo","layoutId":"main","index":0}
```

The index is the zero-based position in the compiled layout, including repetitions. Omitted fields default to the live show and occurrence when it matches the selected show. The reply contains a JPEG data URL in `data`. Requests queued before approval, other revisions or occurrences, the editor, output lock and thumbnails above 350 KiB are rejected. This is a reviewed static image. The request cannot open a file or capture the active audience window.


## Verification

The native tests check exported PNG and thumbnail pixels, hidden columns, zoom, rotation, off-center pivots, alpha, JPEG orientation, invalid crops and changes to the source. The desktop regression uses an isolated Xvfb session and a private SaveFile portal.

```sh
FREESHOW_TEST_DISPLAY="$DISPLAY" /usr/bin/python3 src/slide_image/desktop.py /tmp/slide-image target/debug/freeshow-gpui
```
