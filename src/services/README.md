# Planning Center Services

In **Settings → Planning Center Services**, choose one of the following ways to review an order of service.

- **Connect and read** uses your own Planning Center personal access token pair. Enter its application ID and secret directly in the native app. Keep the secret private. Select a service type, then an upcoming plan. Refresh reads the selected list again. Only use credentials for an account and organization you have permission to access.
- **Open plan JSON…** reads the local JSON response from the Services plan items endpoint. Include all pages together in the top-level `data` array and remove pagination links after merging. To include the service date and title, add the plan resource as `plan` alongside `data`. The reader accepts at most 2 MiB and 1,000 entries.

## Review the order

Items begin as blank shows with descriptive titles. **Match current shows** uses a local copy when exactly one show in the current project matches the title after case and whitespace normalization. Duplicate names and media items stay blank. Check the labels and review local actions and media before presenting. **Open service copy** archives the current session, then opens a new project with the sections, items and service lengths. Undo restores the original project.

Planning Center access is read-only. The app does not fetch attachments, music, lyrics or arrangements. It supports manual refresh of one linked service at a time. There is no background polling, account-wide sync or live service control.

## Refresh a linked service

1. Open the project you previously imported with **Open service copy**. In **Settings → Planning Center Services**, reconnect to the same service type and select the same plan. For offline rehearsals open the updated JSON for that plan.
2. Choose **Compare loaded plan** to compare the visible plan to its last accepted version. **Refresh and compare** reads the selected plan again first. It uses Planning Center or the single local JSON file you chose.
3. Read **Local** decisions, proposed **Update** lines and the resulting **Order**. Use **Next page** for longer reports. **Dismiss comparison** leaves the project untouched. **Apply reviewed update** saves the accepted plan and updates the working project in one undoable edit. The selected show follows its new position. Applying a plan never takes a slide live.
4. Use **Undo** to restore the earlier order, metadata and comparison baseline. Save the revised service in Project Home when ready.

The reader tracks item IDs across refreshes. It keeps the actual slides, local media, actions and show IDs. New items become blank shows or section headings. Titles on unrenamed placeholders and headings, durations, the service name and date can follow the plan. Locally edited fields take precedence. A locally removed item stays removed. Items dropped by the provider stay in the local project. When the local order has changed or includes additional rows, or when a provider removes items, new items append in plan order and existing items stay in place.

The desk rejects mismatched plan IDs, ambiguous links, incompatible item types and locked rows. It discards a stale update if the active project changes. For older native imports without a baseline, the first comparison can establish one when the existing item IDs, sections and sequence agree. This first step only records links. If the order is ambiguous, use **Open service copy** to review a separate version.

### Rehearse offline

For repeatable comparisons, include both the numeric service type ID and plan ID as strings. A Services plan relationship at `plan.relationships.service_type.data.id` can supply the service type ID. Files without these IDs can still be opened as independent copies. Use a regular local JSON file outside linked or network folders. This example contains only synthetic data.

```json
{
  "service_type": {"id":"45","attributes":{"name":"Morning"}},
  "plan": {"id":"123","type":"Plan","attributes":{"title":"Sunday","sort_date":"2027-02-28"}},
  "data": [
    {"id":"50","type":"Item","attributes":{"item_type":"header","title":"Opening","sequence":1}},
    {"id":"12","type":"Item","attributes":{"item_type":"item","title":"Reading","sequence":2,"length":60}}
  ]
}
```

### Controller refresh

Start the [authenticated local API](../api/README.md) before opening Services. On the linked plan preview, choose **Allow API refresh**. A controller can now initiate a comparison over WebSocket or REST POST while this page stays open.

```json
{"action":"sync_content_provider"}
```

Only the operator can choose the account, source or plan and apply changes. The command accepts no arguments. A successful request queues a background read. Wait at least five seconds between requests and finish or dismiss the current review before requesting another.

```json
{"action":"get_content_provider_sync"}
```

The status response includes `approved`, `canSync`, `busy`, `failed`, `review`, `changes` and `conflicts`. The counts refer to lines in the comparison. Titles, file paths, credentials and service IDs remain private. **Revoke API refresh**, **Clear session**, closing Services, locking output or restarting the API ends access.

## Connection and privacy

Network requests use the Services v2 API at `api.planningcenteronline.com` over HTTPS, with no redirects or external links. A refresh reads plan details and up to ten item pages within 35 seconds and 8 MiB total. The account fields are masked. **Clear session**, leaving this page or locking the output discards the connection. No credentials are written into the project. Imported titles, dates, lengths, types, order and identifiers are saved with the service for future comparisons. Treat these files as private.
