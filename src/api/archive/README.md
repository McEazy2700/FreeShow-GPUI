# Archiving a local copy

## Operator controls

- In **Show → Shows → All shows**, select one or more local library copies. Choose **Archive**, check the selection and choose **Confirm archive**. **Archived shows** displays archived copies in the same library. Choose **Restore** and confirm, then **Back to shows**. Search and filters stay in effect. Up to 1,000 unlocked public shows can move together. A protected or missing selection cancels the whole change. Manage private entries or archived categories in Library.
- In **Project Home**, use the pencil beside a saved project and choose **Archive**. To restore it, open the **Archive** tab, choose the project’s pencil and select **Unarchive**. **History → Restore** has a different purpose. It changes the current version of a saved project.

Archiving hides a copy from the normal list. It retains the library show, saved service, project history and media references. Existing copies in other services and the current live output stay as they were. A saved service can still use an archived library show. These operations have their own reverse action and leave the current service’s undo stack alone.

## Authenticated local API

The upstream action names `delete_show` and `delete_project` archive a local copy here. Permanent deletion is unavailable. The matching reverse actions are `restore_show` and `restore_project`. Use an authenticated WebSocket or REST POST on the loopback API.

1. Start the local API. Select exactly one eligible public show in **All shows**, or open a saved project's pencil menu. Choose **Allow API archive once**. To restore instead, select an archived copy and choose **Allow API restore once**. The permission allows any authenticated client of that API session to review that one target and apply one change in the specified direction. Keep the selection open. **Revoke API access** withdraws permission immediately.
2. Within 60 seconds, send a preview. An explicit `id` is optional here and must match if supplied.

```json
{"action":"delete_show","preview":true}
```

3. Review the returned `data.id`, `data.name` and `data.archive`. The response also contains `applied:false`, `reversible:true` and an opaque `revision` for this approval. Send the same action with the exact ID and revision from the preview. For example, if the approved show has ID `welcome` and the preview returned the illustrated revision, send

```json
{"action":"delete_show","preview":false,"id":"welcome","expectedRevision":"8b57503af85f49dca12d906db2757410"}
```

4. Require `data.applied:true` before reporting success. The permission is consumed. After a timeout, check the local list before trying again.

Projects use their local Project Home ID. Shows use the approved library copy's ID. Folders, service rows, the clipboard and private or protected copies are ineligible. There is no file path parameter. Unexpected fields, unapproved actions, expired or stale revisions, a changed selection, a locked operator, an API restart or a conflicting library write prevent publication. Large libraries that exceed the API deadline can use the local controls.
