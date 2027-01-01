# Review duplicate shows

1. In **File → Show library**, choose one saved library and **Shows**. Search or filter by category or favorites first if you want to narrow the scan.
2. Select **Review duplicates**. The review excludes private, locked and archived copies and archived categories, even when **Archived and private** was on.
3. Move between groups, compare creation and modification dates in local time and use **Inspect text** to read the full static text. **Select for archive** and **Selected for archive** toggle one copy at a time. Every group must keep at least one copy.
4. Choose **Review archive** to see the exact selection. **Back to selection** lets you revise it. The separate **Confirm archive** command updates the library index. Leaving the review before confirmation discards your selection.
5. To reverse an archive, choose **Archived and private**, open the copy and select **Restore**. Bulk restore is available in **Shows → All shows → Archived shows**.

The review groups titles without regard to case and ignores up to three trailing digits. It preserves ranges, chapter-and-verse references and four-digit years. A similar title is only a candidate.

The shortcuts replace your selection across all groups.

- **Select matching text** keeps the first copy of each distinct nonempty static text and selects subsequent matches. It reads each source slide once, including child and unplaced slides. Active layout order comes first. Different slide IDs and linked repeats can still match. Line breaks and text case matter. Text marked literal retains braces. Other dynamic fields are omitted. Slides with no static text cannot match by text alone.
- **Keep last modified** selects copies with a known modification date earlier than the latest in their group.
- **Keep first created** selects copies with a known creation date later than the earliest in their group.

Date shortcuts keep all copies tied for the chosen date and skip unknown dates. They can select different text. Static text ignores formatting, media, stage notes, playback and actions. Inspect originals separately if these differences matter.

Review is local. It never edits imported folders, project rows, linked assets or saved services. The worker checks the library index and the file contents of every affected group before archiving. Reload and rescan if files have changed. The worker reads up to 8,192 candidate copies, 4 MiB per file and 128 MiB total. Extracted text is capped at 128 KiB per copy and 32 MiB total. A selection can contain up to 1,000 copies. Narrow the filters for larger collections.
