# Rotated items in FreeShow slides

The native preview, slide thumbnails and program output read the same rotation from existing `.show` items. For example, this box rotates 30 degrees clockwise around its top-left corner.

```json
{
  "type": "text",
  "style": "left:300px;top:100px;width:600px;height:160px;background:#2455a7;transform:rotate(30deg);transform-origin:top left;",
  "lines": [{"text": [{"value": "Entrance", "style": "font-size:90px;color:#ffffff;"}]}]
}
```

A missing origin means the center. The renderer also accepts `rotateZ()`, the CSS `rotate` property, angles in degrees, radians, gradians or turns, and origins specified with percentages, design pixels or edge keywords. Positive angles turn clockwise. When the individual rotation and the transform both contain a simple rotation, they add.

## Editing

Click a rotated item inside its tilted box. The empty corners of the surrounding rectangle pass clicks through to lower items. The eight handles on a single selection follow the outer bounds. Dragging a handle scales the item proportionally. Apply stores the updated source coordinates and retains the transform, including a custom origin. Undo restores the previous coordinates. Group placement, alignment tools, keyboard nudge limits and position fields still operate on source boxes. Drag the orange rotation handle, type an angle in **Degrees**, or use Alt plus Left or Right. See [editing slide items](../position/README.md) for shortcuts and multiple selection. Angle edits use a single upstream-compatible `transform:rotate(...deg)` and preserve the original transform origin.

## Drawing and limits

- Text uses system fonts and native glyph outlines with font family, weight, style, size, ink, highlights, strike, underline, per-line alignment and padding. GPUI draws vector paths after layout. Text can briefly appear upright while the background font index loads. Missing outlines, bitmap-only glyphs and labels above 4,096 UTF-8 bytes or 18,000 path commands fall back to the ordinary upright text renderer. The editor's geometric hit box can still reflect the imported angle during a font fallback. Font substitution, wraps and glyph metrics can vary between systems.
- Panels, clip polygons, ellipses, rounded corners, borders, linear and radial fills and outer shadows use transformed geometry. Inset shadows on turned panels are omitted.
- Local PNG and JPEG stills use the existing decoder and filter cache. A worker maps pixels back to the source, interpolating in premultiplied alpha. The rotated result is limited to approximately 2.1 megapixels and 4,096 pixels per side. Preview and program share a variant. Proportional resizing can reuse it until Apply. Pending variants count toward the 48-entry and 128 MiB cache limits. The source file stays unchanged.
- For rotated local PNG and JPEG items, a **Clip** trims the visible rectangle before rotation. Its pivot stays on the original item. A **PPT** crop (including legacy crops without an explicit type) keeps the full rectangle and enlarges the image inside it. Fit is computed against the expanded media before clipping. The editor's rotated hit area follows the cropped rectangle. Transparent artwork and the empty bars in a contained image remain selectable within that rectangle. A malformed crop hides the picture. Cropping is non-destructive, so the original file still contains the entire image. The [PNG slide exporter](../slide_image/README.md) shares this sampler and refuses unsupported crop combinations.
- Video, cameras, animated formats, widgets, scrolling items and complex transform lists stay on their existing upright paths. Output macro buttons also stay upright so the visible button and its action region remain together. Arbitrary CSS, external assets and scripts are never evaluated by the rotation parser.

## Verification

Unit tests exercise unit conversions, offsets, pivots, inverse hit tests, proportional resizing, malformed transforms, crop protection, alpha interpolation, image fitting, mask geometry, cache reuse and pending eviction. The X11 regression uses a disposable show and synthetic artwork. With the application's isolated Xvfb test desktop active, run the following command from the repository.

```sh
FREESHOW_TEST_DISPLAY="$DISPLAY" python3 scripts/rotation.py /tmp/rotation-checks target/debug/freeshow-gpui
```

The script compares the silhouette of a quarter-turn glyph to the upright one, checks a tilted panel, a polygon rotated about its corner, and four distinct image quadrants on program output. It then moves the tilted item, applies and undoes the change, and clicks through an empty corner to move the lower item.

The crop-specific X11 fixture uses synthetic PNGs, two opposing PPT crops of the same file and an invalid crop. It checks program pixels, moves the visible part of a turned clip, undoes the change, then moves a lower layer by dragging in the trimmed part.

```sh
FREESHOW_TEST_DISPLAY="$DISPLAY" python3 src/rotation/desktop.py /tmp/turned-crop-checks target/debug/freeshow-gpui
```
