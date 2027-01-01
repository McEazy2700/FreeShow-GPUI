# Clipboard shows and slide splitting

## Import from clipboard

Use **Ctrl+Alt+I** to turn copied text into a new show in the current project. Each paragraph becomes a slide. A blank line, including one containing only spaces, ends the previous slide. An ordinary line break stays inside the slide. The first line supplies a unique show title when suitable. A selected show category carries over. The new show is selected for review without taking it live.

The importer reads plain text only. It ignores clipboard metadata, formatting and private FreeShow references. Markup, URLs, paths, bracket labels and notes separators stay visible as text. No links are opened. Text boxes imported with braces carry a native `gpuiLiteral` flag so dynamic fields stay literal in the native renderer. To use live fields, add a new text box. Other applications may interpret fields differently if you export these slides.

The limits are 256 KiB, 2,048 lines, 16 KiB per line and 512 slides. Empty text, binary controls and hidden bidirectional overrides are refused. Review copied text before importing because the new show is saved in the project. The regular Paste command still adds a slide to the current show.

## Cut in half

In **Show**, select one slide or mark several, then press **Alt+Enter**. Each applicable source slide gets one continuation immediately below it. The first half keeps the original ID. The second is a child of the same group. Splitting a parent inserts its continuation before its existing children. Repeated groups and other linked layouts reflect the split, with their own transition and disabled settings. Make a group unique first for an isolated change.

Each eligible text box is divided separately. For five nonempty lines, the first slide receives three. For a single long line, the split favors central punctuation, then whitespace. A short label or an unbroken word stays intact. Rich runs, alignment, notes, static artwork and line annotations are retained. Chord offsets use UTF-16 units. Native scripture footers stay on both pages. Layout actions, timers, media start commands and interactive button assignments stay with the original slide.

One Undo reverses the whole command. A protected occurrence, malformed marker or ambiguous shared child cancels the operation before the project changes. Shows with positional arrays of dynamic values need per-slide fields before splitting. The command edits Show selections only. It does not divide an in-progress text selection in the Edit canvas.
