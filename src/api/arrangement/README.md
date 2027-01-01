# Edit a show arrangement from the local API

Use an authenticated local WebSocket or send one JSON object per authenticated REST POST. REST GET rejects edits. On the operator desk, open **Show** or **API**, unlock output, finish drafts and close any context menu or multiple selection. Use **Undo** on the desk to reverse each change.

Use a show ID from `get_shows` or use `"active"` for the operator's selected show. The selected show may differ from the live output. Query `{"action":"get_show_layout","id":"active"}` before editing and refresh the list after structural changes. Replace example IDs below with existing IDs in your show.

| Request | Effect |
| --- | --- |
| `{"action":"change_layout","showId":"active","layoutId":"short"}` | Switch the selected show's arrangement to the existing layout named by its ID. |
| `{"action":"disable_slide","index":1,"value":true}` | Disable the second slide occurrence. Use `false` to enable it or omit `value` to toggle. Optional `showId` and `layoutId` target another show or layout without opening it. |
| `{"action":"add_group","showId":"active","groupId":"verse-1"}` | Append a linked repeat of an existing parent slide. Use the parent `id` from `get_groups`. Children follow the parent. Occurrence actions and overrides stay on the original. |
| `{"action":"rearrange_groups","showId":"active","from":2,"to":0}` | Move the third parent group to the first position, with its children and occurrence options. |

These positions are **zero-based**. For `disable_slide` use the flattened `index` including children. For moves use the parent `layoutIndex`. Disabling a parent suppresses all its children. Enable the parent before enabling a child. Other linked occurrences keep their own flags.

## Live safeguards

These edits leave the current audience and stage take intact. The navigation cursor follows a moved occurrence. The stage preview of the next slide refreshes on the next take. If a new layout omits the live occurrence, clear output locally before switching. Stop automatic advance before editing the active order of a selected or live show.

Only existing, unlocked show entries in the loaded project are eligible. The API rejects missing or ambiguous references, edits across locked groups, invalid fields and layouts over 20,000 slides. No file paths or new actions can be supplied. Repeating an explicit setting already in effect leaves undo history unchanged.
