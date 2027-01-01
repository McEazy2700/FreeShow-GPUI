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

## Automatic slide advance

Send the following over an authenticated WebSocket or REST POST to make
each occurrence in the selected layout advance after seven seconds.

```json
{"action":"set_next_slide_timer","value":7}
```

Use whole seconds from 0 to 86400. All occurrences receive the same delay,
including repeated groups, children and disabled slides. Disabled slides
stay disabled. The current take remains unchanged. On your next take the
normal slide advance timer starts. One **Undo** restores all the prior
timings and loop markers. Repeating the same setting adds no Undo step.

The final occurrence receives a return-to-start marker. As in FreeShow,
a single earlier marker on an enabled occurrence moves to the end.
Multiple intentional loop points are preserved. A disabled last occurrence
will not trigger its loop while skipped. Review these markers before a
looped presentation.

- Use `get_show_layout` to read each occurrence's `data.nextTimer` and
  `data.end`. The same flags are included in the active layout of `get_show`.
- The active show and its active layout are the only write targets.
  Optional `showId` and `layoutId` guard against stale selection. A mismatch
  rejects the edit. For example, after checking `get_shows` and `get_show`, send
  `{"action":"set_next_slide_timer","showId":"demo","layoutId":"main","value":7}`.
- Stop timeline playback, recording, timecode and any active automatic
  advance before editing. `clear_next_timer` cancels the current countdown.
  Any locked occurrence or malformed timer rejects the entire edit.
- Send `{"action":"set_next_slide_timer","value":0}` to remove the saved
  timers and their last marker. Clearing an already untimed layout leaves
  manual markers untouched.

### Previous GPUI countdown behavior

Earlier GPUI builds scheduled one advance for the current output. To
keep that behavior, explicitly request live scope. The example below
advances once after seven seconds, leaving the saved layout unchanged.

```json
{"action":"set_next_slide_timer","scope":"live","value":7}
```

Use zero in live scope to cancel just that countdown. Both scopes require
WebSocket or REST POST. REST GET now returns 405 to prevent accidental
project edits. The OSC command retains its original one-shot behavior.
