# Project Home and active project edits

Use an authenticated local WebSocket connection or REST POST. An API client can open an editable copy of a saved service, prepare a new service or edit the active one. **Use Project Home in the app to save a new snapshot or update an existing one.** Remote edits participate in ordinary Undo, Redo and session autosave. You can open a protected project and switch away again. Its response includes `readOnly:true` and edits are blocked. They do not overwrite, archive or delete saved projects.

## Open a saved project

`get_projects` without a scope still shows only the active service. Request the shelf explicitly to see available Project Home names, IDs, folder names, template flags and item counts. The optional `offset` starts at 0. The default page has 128 entries and the maximum is 256. Each page includes the total and a `shelfRevision` value. Archived projects and folder rows are excluded.

```json
{"action":"get_projects","scope":"shelf","offset":0,"limit":50}
```

Prefer `id_select_project` with an ID from that response. The local ID distinguishes saved copies even if they came from the same original FreeShow project. Export still uses the original FreeShow ID. `name_select_project` requires a unique, exact name ignoring case. `index_select_project` uses the **one-based** index from the alphabetically ordered shelf across all folders.

Review a candidate by sending `preview:true`. Supply the returned `revision` and `shelfRevision` in the follow-up request to cancel the change if either the editable project or the saved shelf changed. The numbers below are examples. A shelf listing also returns the current editable service’s `activeId` and `revision`.

```json
{"action":"name_select_project","value":"Evening","preview":true}
```

```json
{"action":"id_select_project","id":"0123456789abcdef0123456789abcdef","expectedRevision":9,"expectedShelfRevision":3}
```

```json
{"action":"index_select_project","index":2,"expectedShelfRevision":3}
```

## Edit the active service

Use `get_project` to check row order and occurrence IDs. The literal `active` always identifies the editable service. To target a different saved project, open it first. These actions also accept `preview` and `expectedRevision`.

| Action | Result |
| --- | --- |
| `create_project` | Opens a named service with one blank show. An optional new `id` accepts up to 128 ASCII letters, digits, hyphens and underscores. The current ID, `active` and 32-digit hexadecimal shelf IDs are reserved. |
| `rename_project` | Changes the active service title. Project names must fit in 180 UTF-8 bytes. |
| `add_to_project` | Appends a fresh occurrence of an existing active show. Optional `data` accepts `"type":"show"` and a `layout` ID. The new row starts unplayed. Select other shows via the native Shows drawer. |
| `remove_project_item` | Removes a single one-based row. Include `expectedShowId` to protect against a changed order. Attached section headers and unsupported entries remain in the project. The final row and the current live row cannot be removed. |

```json
{"action":"create_project","name":"Morning service"}
```

```json
{"action":"rename_project","id":"active","name":"Morning rehearsal"}
```

```json
{"action":"add_to_project","projectId":"active","id":"show-id","data":{"layout":"layout-id"},"preview":true}
```

```json
{"action":"remove_project_item","id":"active","index":2,"expectedShowId":"occurrence-id","expectedRevision":12}
```

A successful response contains `action` and `data`. Check `applied`, `preview`, `changed`, `count` and `revision`. Previews leave the service and history untouched. Generated IDs become final only when applied. Repeating an unchanged rename creates no undo step.

## Safeguards

- Finish local drafts or selections, unlock output and stop automatic advance or timeline playback before editing. Use the Show or API page with Project Home closed. Project edits never take a cue.
- Clear live slides, scenes, motion and overlays before creating or opening a project. Each successful switch saves the previous service to Previous projects. Allow two seconds between switches.
- Only one project request can run at a time. A session stop, deadline expiry, changed project, changed private selection or newly opened tool can cancel a pending edit. Refresh state before retrying. For large services that exceed the local API timeout, open them in Project Home.
- Stored snapshots are loaded only by validated shelf IDs. The connection cannot specify file paths, media URLs, arbitrary row metadata or replacement project documents. Mutations through REST GET return 405.
