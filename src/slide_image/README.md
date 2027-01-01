# Export a slide image

Select a cue and open **File → Export slide image**. Check the design, then use **Save PNG** to choose a new local file. The exported image is 1920 × 1080. This command will leave existing files unchanged. Changing the selection or editing the show requires a fresh preview.

The exporter reads the active layout on a worker. It draws solid colors, gradients, polygon and ellipse shapes, rotated text, text styles and local stills. It uses the vector glyph paths shared with rotated GPUI text. Hidden layers and stage notes are excluded. Live values, transitions, overlays and shadows are outside this still design. Fonts, line wrapping and borders may differ from a running output. Cropped or filtered media, timed items, reveals, camera items and video require a different slide. Private or disabled slides and visible private items block export.

## Controller access

Enable the local API and then use **Share JPEG via API** in the preview. This grants read access to the reviewed 960 × 540 image to all authenticated clients of the running local API. Stop sharing in the preview or stop the API to revoke it. Refresh also revokes it. Copies already downloaded by clients remain with those clients.

Send an authenticated POST request or a WebSocket message like the following.

```json
{"action":"get_slide_thumbnail","showId":"demo","layoutId":"main","index":0}
```

The index is the zero-based position in the compiled layout, including repetitions. Omitted fields default to the live show and occurrence when it matches the selected show. The reply contains a JPEG data URL in `data`. Requests queued before approval, other revisions or occurrences, the editor, output lock and thumbnails above 350 KiB are rejected. This is a reviewed static image. The request cannot open a file or capture the active audience window.
