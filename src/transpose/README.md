# Transpose a show

Open a text box in **Edit**. **Entire show** moves every saved chord in the show up or down one semitone. If a show has a recognized key, **Edit chords → To key** offers all twelve keys. The highlighted key is the current one. The other buttons show the exact spelling each change will save. They take the shortest route, using sharps going up and flats going down.

**This box** changes the bracketed draft only. **Apply chords** saves it. Choosing **Entire show** or a target key also saves a valid pending slide draft in the same undo step. Use **Undo** to restore the original spellings and slide content. Transposing back in the opposite direction may choose an enharmonic equivalent.

For a musician who needs a different key on one display, use the stage layout's **Chords** controls. Stage transposition only changes that display. It adds to any transposition already saved in the show.

## Local API

Send one command through the [authenticated local API](../api/README.md) over WebSocket or REST POST. Omit `id` or use `"active"` for the selected show. To edit another show in the loaded project, use its exact ID from `get_shows`.

```json
{"action":"transpose_show_up","id":"active"}
```

```json
{"action":"transpose_show_down","id":"existing-show-id"}
```

Each command moves the show one semitone and creates one project undo step. The desk must be unlocked and on **Show** or **API**. Finish drafts and close popups and slide selections first. An invalid target or protected change fails the whole request. The selection, active advance timer and live take stay in place. Take the slide again to put the new version on stage.

## Scope and limits

- Transposition updates FreeShow chord annotations in all source slides, including children, hidden items and alternate layouts. Linked repeats share one change. Chord identifiers, UTF-16 positions, rich text and occurrence options are retained.
- Literal lyrics in brackets, section labels, notes and audio are untouched. Use **Edit chords** to enter a chord above a syllable. The command requires at least one recognizable chord.
- Conventional uppercase A–G roots, ASCII and Unicode accidentals, common extensions and slash bass notes are supported. Unrecognized symbols stay unchanged. Key metadata accepts a single root with an optional major or minor designation. There is no guessing a key from the first chord.
- An affected lock or read-only flag, including one on a linked occurrence in another layout, stops the edit. A malformed chord record, a symbol over 256 bytes or more than 200,000 changes also stops it.
