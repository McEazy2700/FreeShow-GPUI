# Background color controls

In **Edit**, scroll past **Next after media** to **Background color**. Use the minus and plus buttons to adjust brightness, contrast, saturation, hue, grayscale, sepia, inversion or opacity. Each step is ten percentage points, or fifteen degrees for hue. The changes appear on the editing canvas. Take the slide again to update a live presentation. **Reset** removes this occurrence's filter. Undo restores it.

The controls write FreeShow's `filter` property on the active layout slide or child. Two references to the same slide can look different. Clearing or replacing a background follows the normal layout rules. Inherited images and linked video keep the source media's `filters` or `filter` settings, followed by the current occurrence's filter. A source filter remains active after resetting only the occurrence. An image inside a slide uses its own saved filter. Text and other overlaid items keep their original colors.

## Playback and compatibility

- Neutral settings leave the original RGB and alpha values untouched. Filtered stills load asynchronously. The app caches up to 48 completed variants or 128 MiB of transformed pixels, whichever is reached first. Each transformed image can have up to 1,024 frames and 128 MiB of decoded pixels.
- Linked video retains one original frame so a paused clip can change filters without seeking or compounding edits. The operator and audience displays share one transformed frame. Manual player previews, cameras, screen capture and network inputs stay independent.
- Supported functions are `brightness`, `contrast`, `saturate`, `hue-rotate`, `grayscale`, `sepia`, `invert` and `opacity`. Numeric factors and percentages are accepted. Hue supports degrees, radians, gradians and turns. Each source string is limited to 2,048 bytes and 16 operations. Brightness, contrast and saturation are capped at 10×. Other factors are capped at 100%.
- Color mixing uses a combined matrix with a final clamp. Extreme chains that clip intermediate colors can differ from browser rendering. Independent channel adjustments use a lookup table and clamp after each operation.
- Blur, backdrop effects and custom expressions are unavailable. A numeric blur is skipped while applying other supported colors. Unrecognized filter chains are retained in the document and left inactive. The editor asks for an explicit reset before replacing custom syntax. No filter can open a URL, load code or request a device.

## Tests

The unit tests cover channel ordering, opacity, hue units, identity, malformed input, repeated and disabled references, child layout edits, saved metadata and paused video. The native operator scenario checks editing while a slide is live, reset and undo.

On an isolated Xvfb display with a window manager and the dependencies of `scripts/visual.py`, set `FREESHOW_TEST_DISPLAY` to the test display and run `/usr/bin/python3 scripts/filters.py /tmp/filter-proof target/debug/freeshow-gpui`. The script samples generated PNG swatches, an independently filtered image item, unaltered title text and the repository's moving video test bars. It saves an audience screenshot for each test.
