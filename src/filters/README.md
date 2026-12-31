# Background color controls

In **Edit**, scroll past **Next after media** to **Background color**. Use the minus and plus buttons to adjust brightness, contrast, saturation, hue, blur, grayscale, sepia, inversion or opacity. Each step is ten percentage points, fifteen degrees for hue or two source pixels for blur. The changes appear on the editing canvas. Take the slide again to update a live presentation. **Reset** removes this occurrence's filter. Undo restores it.

The controls write FreeShow's `filter` property on the active layout slide or child. Two references to the same slide can look different. Clearing or replacing a background follows the normal layout rules. Inherited images and linked video keep the source media's `filters` or `filter` settings, followed by the current occurrence's filter. A source filter remains active after resetting only the occurrence. An image inside a slide uses its own saved filter. Text and other overlaid items keep their original colors and stay sharp.

## Playback and compatibility

- Neutral settings leave the original RGB and alpha values untouched. Filtered stills load asynchronously. The app caches up to 48 completed variants or 128 MiB of transformed pixels, whichever is reached first. Each transformed image can have up to 1,024 frames and 128 MiB of decoded pixels.
- Linked video retains one original frame so a paused clip can change filters without seeking or compounding edits. The operator and audience displays share one transformed frame. Manual player previews, cameras, screen capture and network inputs stay independent.
- Supported functions are `brightness`, `contrast`, `saturate`, `hue-rotate`, `blur`, `grayscale`, `sepia`, `invert` and `opacity`. Numeric factors and percentages are accepted. Hue supports degrees, radians, gradians and turns. Each source string is limited to 2,048 bytes and 16 operations. Brightness, contrast and saturation are capped at 10×. Blur accepts pixels up to 100px. Other factors are capped at 100%.
- Color mixing uses a combined matrix with a final clamp. Extreme chains that clip intermediate colors can differ from browser rendering. Independent channel adjustments use a lookup table and clamp after each operation.
- Background blur uses three passes of a box filter to approximate a Gaussian. Multiple blur radii combine by adding their variances. The renderer averages colors weighted by alpha, extends the edge pixels and scales down high-resolution sources before filtering. The working image is limited to 230,400 pixels for video or 921,600 for stills. Large blurs use smaller textures. The exact edge falloff, blur radius at different resolutions and clipping can differ from a browser.
- A single video worker processes one frame at a time. If playback is faster, it skips intermediate frames. Switching to a different blur can briefly show black until a processed frame is available. Removing the blur immediately restores the last original frame with any remaining color adjustments.
- Backdrop effects and custom expressions are unavailable. Unrecognized filter chains are retained in the document and left inactive. The editor asks for an explicit reset before replacing custom syntax. No filter can open a URL, load code or request a device.

## Tests

The unit tests cover channel ordering, opacity, hue units, identity, malformed input, repeated and disabled references, child layout edits, saved metadata and paused video. The native operator scenario checks editing while a slide is live, reset and undo.

On an isolated Xvfb display with a window manager and the dependencies of `scripts/visual.py`, set `FREESHOW_TEST_DISPLAY` to the test display and run `/usr/bin/python3 scripts/filters.py /tmp/filter-proof target/debug/freeshow-gpui`. The script samples generated PNG swatches, an independently filtered image item, unaltered title text and the repository's moving video test bars. It saves an audience screenshot for each test.


For a blur-specific visual check use `/usr/bin/python3 src/filters/visual_blur.py /tmp/blur-proof target/debug/freeshow-gpui` in the same isolated environment. The check measures edge widths with and without filters, transparent-edge color bleed, and motion in both blurred and restored video.

The optimized kernel benchmark runs independently of GPUI and the decoder. It reports median processing time after a warm-up, the size of the output texture and reusable buffer capacity. It excludes video decoding, texture uploads and presentation latency.

```sh
rustc --edition 2024 --test -O src/filters/benchmark.rs -o /tmp/blur-bench
/tmp/blur-bench --include-ignored --nocapture --test-threads=1
```
