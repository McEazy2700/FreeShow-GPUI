# PowerPoint placement and rotation

Import a local `.pptx` or `.ppsx` with **File → Import shows**. Check the imported slide in Edit and use the [rotation controls](../rotation/README.md) to adjust supported items. Use [Export PowerPoint](export/README.md) to save the active layout as a new presentation. Keep the source file for future edits to Office-specific features.

## What survives conversion

- Rotated text boxes, preset shapes and embedded pictures keep their position, unrotated box size and clockwise angle. Text and its backing shape become separate layers. Text insets, an additional text-body rotation and the keep-text-upright flag are taken into account.
- Nested groups are flattened into slide layers. The importer maps each child's center and axes through the group's placement, coordinate system, rotation and flips. The group itself cannot be edited after import. An inherited placeholder uses its layout or master placement when the slide supplies none.
- The importer applies picture crops and flips to the imported image copy. The turn remains editable. Editing the copy cannot recover cropped-out source pixels.
- During export, simple CSS rotations on supported items become native PowerPoint transforms. DrawingML uses 60,000 angle units per degree. For a box rotated around a corner, or a picture whose visible crop is off-center, export moves the center to keep the visible result in place. The exported rotation handle uses PowerPoint's center pivot. Subsequent rotations in PowerPoint will turn about that center.
- Exported picture clips and zooms retain the full underlying image. Remove sensitive pixels before adding the picture to a presentation.

## Review warnings

Some transformations have no equivalent in the native editor. Stretching a group unequally along its two axes can shear a rotated child. The importer keeps the center, edge lengths and horizontal angle and approximates the other axis with a right angle. Mirrored asymmetric shapes, vertical writing modes and rotated chart or table frames may look different. Missing, extreme or malformed transforms use the available fallback placement. Check the `gpuiPptx.unsupported` list in the imported show for conversion warnings.

The [native rotation limits](../rotation/README.md) apply, including the 4,096-byte text limit. Very small turns may appear upright. Fonts, line wrapping and outlines can vary by platform. Unsupported CSS transforms export upright with a warning.

## Verification

The `text::pptx::tests` fixtures write and reopen zipped presentations and inspect DrawingML coordinates and angles. They cover nested groups, picture flips, text insets and body angles, a layout placeholder with a fractional signed angle, a clipped picture, a corner pivot, malformed angles and nonuniform group scaling. They use synthetic images and require no Office installation.
