# Song usage

Open **Settings → Song usage**. Logging starts off every time FreeShow launches. Choose **Log this session** before presenting and **Rehearsal** before a practice run. A badge at the top of the operator window shows when logging is on. Clicking the badge opens the report.

The default **All text shows** mode captures presentations as well as songs. Switch to **Songs only** to include shows with the built-in song category, a CCLI number, composer, artist, musical key or a Chorus group among the first 128 cues. This is a filter to help prepare reports. Review the list before submitting usage to a licensing organization. Reports stay on your computer.

## What counts?

A live take must reach an open audience window and paint a frame containing visible text. Selecting a row privately, editing, opening a preview, recording alone or using only a stage display adds nothing. Private shows and text items, disabled slides, standalone media, overlays and scripture are excluded. An audience window on the operator's monitor counts too. The application can detect rendering but cannot tell if a projector is switched on or a window is covered. Use Rehearsal if an audience window is open for testing.

Advancing slides within a show or displaying the same take on several screens counts once. Presenting another text show and returning counts a new use. Separate project occurrences, even with the same name, count separately. Clearing the entire program or pausing and restarting logging begins a new run. Output visibility, delayed text and reveals are checked when the frame is painted.

## Reports and recovery

- Search by title, credit or CCLI number, optionally enter inclusive local dates in YYYY-MM-DD format, and select **Apply filter**. **Song totals** groups by CCLI number when available, otherwise by show name and author. The totals view shows each group's latest use.
- **Export CSV** saves the individual uses. **Totals CSV** saves counts and the latest presentation time. Both use UTF-8, protect spreadsheet formula prefixes and include the local time zone offset. **Export JSON** writes the original FreeShow `{"all":[{"name":"…","time":…,"metadata":{…}}]}` format with UTC milliseconds. Exports apply to the filtered list. Choose a new file name.
- Pause logging to use **Import JSON** with an existing FreeShow usage file. Review the entry count and first title before confirming. An exact match by time, name and retained metadata is skipped. An invalid or oversized batch leaves the existing log unchanged.
- **Archive & reset** moves the entire current log, including entries outside the filter. Confirm a second time. **View archive → Restore log** restores the entries if they fit. Export the full archive to JSON before replacing a full archive.
- Each profile retains the most recent 1,500 uses in the current log. Older entries rotate into a separate archive of up to 1,500 more. The oldest archived entries expire as that limit is exceeded. Export regularly to preserve longer histories.

The local file is `usage/history.json` inside the active profile. It stores show name, timestamp and selected song credits, copyright, number, CCLI, year and key. No lyrics, presenter notes, media paths, project files or attendee details are collected. Check the titles and credit fields you enter before sharing reports. A background writer atomically replaces the log and prevents concurrent edits. If storage fails, export the affected lists before closing. **Keep in memory** stops further writes until restart and leaves unsaved entries available for export during this session.

## Authenticated local API

Enable the local FreeShow API, then select **Allow this API session** in Song usage. This grant permits that session to pause and resume logging. Rehearsal revokes the grant, and restarting the API requires fresh permission. The API cannot export, import, reset or read your history. An imported show's settings never enable logging.

Use an authenticated WebSocket request or REST POST. The value accepts a boolean, the strings `"true"` and `"false"`, or omit it to toggle. The operator lock and editor block changes.

```json
{"action":"toggle_log_song_usage","value":false}
```

Read the current status with `{"isVariable":true,"keys":["log_song_usage"]}` or display `{log_song_usage}` in a dynamic text field.
