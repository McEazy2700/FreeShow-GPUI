# Edit shows through the local API

Enable the [local API](../README.md) at the operator desk. Use authenticated WebSockets or REST POST for writes. Each example is a separate JSON request. Substitute IDs from the current project.

Open **Show** or **API**, close popups, finish pending edits and unlock output. Stop automatic slide advancement before editing the selected or live show. A successful change adds one project Undo step and queues autosave. The selected occurrence stays selected. **A slide already on air keeps its current frame.** Take the slide again to present the edit.

Read `get_state` before preparing a change. Send its numeric `data.revision` as the optional `expectedRevision` to reject writes after another project edit. Fetch the revision again after each write. Use a specific show ID from `get_shows` to target a particular show even if the operator changes selection.

## Create a show

```json
{"action":"create_show","name":"Welcome","text":"[Opening]\nWelcome\n\nDoors close at 10\n\n[Closing]\nThank you"}
```

This appends one show to the current project. The example has two groups. The first has a parent slide and one child slide. If you omit `name`, the title comes from the initial title metadata or the first line. An existing title receives a numbered suffix. Use `"overwrite":true` with an exact, unique name to update that show in place. Overwriting follows the same structural protections as text editing. If no show has the name, a new one is added. Supply an optional `category` ID from the project's active categories. Use `null` or an empty string to clear the category.

## Edit the whole layout's text

```json
{"action":"get_plain_text","id":"active"}
```

Edit the returned `data.value`. Keep the group headings, child boundaries and text box markers from the response. Use the returned `data.id` or the selected show.

```json
{"action":"set_plain_text","id":"active","value":"[Opening]\nWelcome everyone\n\nDoors close at 11\n\n[Closing]\nThank you"}
```

- Omit `id` to edit the selected show. Group headings use brackets. A blank line starts a new slide. A slide with no new heading belongs to the preceding group. Unheaded paragraphs map to existing slides in order.
- Use the native Quick Edit notation. Keep numbered text boxes in front-to-back order, including language markers such as `[#1:es]`. Keep `[#0]` on a slide without text. A single backslash on a line represents an empty line inside a box.
- Make identical edits to all occurrences of a repeated slide. They share one source, including in alternate layouts. Keep chord annotations in the returned text to retain them. The editor preserves the existing source IDs, item positions, notes, slide actions and occurrence settings.
- You can append new groups at the end. To change the arrangement itself, use the [arrangement commands](../arrangement/README.md) or the local editor. An attempt to remove a slide, split linked repetitions or discard a translation fails as a whole.

## Update public fields of one show

```json
{"action":"set_show","id":"active","value":{"name":"Service opening","meta":{"author":"Team"},"category":null}}
```

`value` accepts an object or a JSON-encoded string. It may include the unchanged public projection from `get_show`. Omitted fields stay intact. The accepted metadata keys are `title`, `artist`, `author`, `composer`, `publisher`, `copyright`, `CCLI`, `number`, `year` and `key`. Values are strings of up to 512 bytes.

For a slide with one plain text item, substitute its visible source ID from `get_show` for `slide-id`.

```json
{"action":"set_show","id":"active","value":{"slides":{"slide-id":{"items":[{"type":"text","lines":[{"text":[{"value":"Welcome everyone"}]}]}]}}}}
```

The update retains the local item and applies text using its existing formatting. Use `set_plain_text` to edit multiple boxes, headings or lines with chord annotations. Changes to layouts, settings, links, hidden content and arbitrary document fields are rejected.

## Apply a local template

```json
{"action":"get_templates"}
```

This local query returns unique entries with `id`, `name` and `canApply`. Wait for the local catalog to load after starting the API. Choose an entry with `canApply` set to true.

```json
{"action":"set_template","id":"template-id"}
```

This changes the selected show's visual style across its source slides. Use the operator's template panel for templates with media, file references or lists.

## Limits

- The full incoming JSON message, including escapes, must fit in 8 KiB. A read can be larger. Use individual `set_show` patches or the local editor for larger documents.
- The editor accepts shows with up to 512 active slide occurrences, 5,000 existing source slides and 8 MiB of native show data. The API can append a show while the project has fewer than 512 rows.
- Enter literal text without braces. Speaker notes, dynamic expressions, media references, file paths as sources and automation cannot be supplied as show fields. Protected or ambiguous targets reject the entire change. The write commands never delete a show or save to an arbitrary file.
