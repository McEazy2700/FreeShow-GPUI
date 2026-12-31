# Calendar feeds

Open **Calendar → Calendar feeds** to preview a remote iCalendar file. For a file already on your computer, use **Import .ics** in the calendar toolbar.

## Add a feed

1. Paste a complete HTTPS or webcal link into the masked field. Choose **Review host**. Nothing has been sent yet.
2. Check the displayed provider hostname and port. A webcal address uses HTTPS. Choose **Download preview** to send the private path and query to that provider once.
3. Review the proposed changes. The preview lists additions, before and after details for updates, and any removed recurrence overrides. It shows local times, abbreviated names and excerpts of locations and notes. Use **Next** and **Previous** for additional pages.
4. Choose **Apply changes**, **Apply including removals** or **Keep session link**. The button reflects the current proposal. **Cancel** leaves your events alone.

A failed connection, parser error or cancelled download does not change your calendar. If the calendar changes while the preview is open, download a new preview. Leaving Calendar or locking output dismisses the preview and cancels pending work.

## Refresh and remove

**Refresh** opens the host confirmation again. FreeShow updates imported events by iCalendar UID and original occurrence time, using the same rules as the file importer. A match can replace local edits to an imported event. Check the before and after details carefully. Native events remain protected.

A complete recurrence series replaces its old set of detached occurrences. Removed overrides appear separately in the review. A timer targeting an occurrence prevents its removal until you change that timer.

Missing events stay in your calendar by default. **Also remove missing events** is available for unchanged events originally added from the same link during this session. An event edited since the last refresh, or a series containing such an event, is excluded from optional cleanup. A feed containing no active events cannot clear your calendar.

**Forget** drops a session link and keeps the imported events. Up to eight links can be retained in memory. When you quit, links and their cleanup history expire. After restarting, paste a link again to refresh matching UIDs.

## Privacy and limits

- A calendar link can grant access to personal events. It stays masked and is never saved as a subscription setting. The provider name is visible for verification. Your clipboard may still contain the link.
- An approved calendar saves event content locally. Provider-supplied event names, descriptions, places and IDs may themselves contain private details. Check them before sharing exported calendars or profile backups.
- No periodic requests or requests from opened documents occur. Downloads require an operator action and use system TLS trust. There is no credential lookup, sign-in, cookie jar or redirect following. Enter the final URL. Links with embedded usernames, passwords or fragments are rejected.
- A request allows 30 seconds, 8 MiB of uncompressed iCalendar data and up to 5,000 event entries. Alarm components, attachments and show automation from a feed never execute.

## Verification

`cargo test planning::subscription::` exercises simulated HTTP replies, link parsing, privacy, scheduling, cancellation, recurring-event replacement, stale previews and timer protection. The desktop scenario uses a synthetic feed with an invalid test domain and injects the decoded response directly. No test needs a calendar account or a live request.
