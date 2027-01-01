# Export the selected show to PowerPoint

Select a show, choose its layout, and use **File → Export PowerPoint…**. Choose a destination ending in `.pptx`. The operation runs in the background and uses the selection as it was when the save dialog opened. PowerPoint does not need to be installed.

The status line reports the number of slides exported and flags content that needs review. Before distributing the file, open it on the intended presentation computer and check line breaks, image crops, skipped content and fonts. Keep a copy of your FreeShow project for editing live features.

## What appears in the deck

- Each enabled cue in the active layout becomes one widescreen slide. Child slides and repeated sections retain their position in the running order. Each repeated slide can be edited independently in PowerPoint.
- Text remains editable. Boxes keep their position, dimensions, paragraphs, alignment, padding and supported run formatting, including size, color, face, bold, italic, underline, strikethrough and highlighting. Fonts are referenced by name. If the destination lacks a font, the presentation program may substitute another one.
- [Static rotations](../README.md) on supported text, shapes and PNG or JPEG pictures become native PowerPoint turns. Export compensates for custom rotation origins and clipped pictures by moving the center. PowerPoint uses that center for further turns.
- Static column, line, pie and doughnut charts include [editable PowerPoint chart data](../charts/README.md). The generated worksheet carries only labels and numeric data.
- Rectangular grids become editable PowerPoint tables with weighted columns and rows, cell text, headings, colors and borders.
- Box, oval, triangle, star, speech bubble, diamond, arrows, hexagon, chevron, pentagon and parallelogram presets use native PowerPoint shapes. Preset gradients, solid fills, opacity and common line styles carry over. Corner radii, gradients, border patterns and custom outlines may look different.
- Local PNG, JPEG, GIF and WebP pictures are embedded. Background images use a centered cover crop. Pictures combine the item’s fit and crop settings. Crops remain editable in PowerPoint, so the underlying photo is still embedded. Remove sensitive pixels in a separate file before sharing. A repeated picture shares its embedded file. Animated images export as still frames. QR codes become static pictures.

## Privacy and limitations

The exporter omits speaker notes, disabled cues, hidden items, project metadata, local media paths, embedded programs and action commands. It creates fresh image files from decoded pixels so filenames and EXIF comments or GPS data stay out of the package. It does not retrieve network resources.

**Review the visible content before sharing.** Text typed into slide boxes, labels and QR codes remains part of the presentation. PowerPoint crops are editable and keep the full image in the deck, including pixels outside the displayed crop. Crop sensitive photos in an image editor before importing them.

This is a static presentation. Audio and video playback, timing, animations, chords, speaker displays, output-specific templates, shadows, live widgets, charts with dynamic values and linked variables are outside this export. Dynamic text tokens remain literal text. The status line summarizes unsupported items, unavailable pictures and simplified effects.

## Limits and failure handling

Use 1–1,000 enabled slides. The exporter limits drawing complexity, slide XML to 4 MiB, total XML to 120 MiB, uncompressed parts to 180 MiB, and the final archive to 192 MiB. It accepts up to 1,800 embedded pictures. Input images must be regular local files, at most 32 MiB and 24 megapixels each. The deck has source image budgets of 256 MiB and 80 megapixels. Unsupported, missing or over-budget source images are skipped with a warning. If the export fails, the temporary package is discarded and any existing destination is left intact.

## Verification

Run `cargo test text::pptx::export` to exercise editable round trips through the native importer, package relationships, clipping, linked slide occurrences, privacy and failed writes. To inspect the synthetic three-slide test deck in another presentation program, set `FREESHOW_PPTX_FIXTURE` to an unused absolute `.pptx` path before running the `interoperability_fixture` test. The fixture uses only generated artwork and sample text.
