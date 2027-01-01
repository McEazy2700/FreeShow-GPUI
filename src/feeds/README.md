# Text and RSS feeds

1. Open **Settings → Text and RSS feeds → Add source** and enter a short name, such as Venue notices.
2. Choose a local UTF-8 .txt file, or enter an HTTPS address and select text or RSS. Check the displayed file name or provider, then request a private preview.
3. Inspect the rows. **Publish text** updates slides, overlays and stage labels that use the field, including a presentation already on screen. **Cancel** leaves the published value unchanged.
4. Select **Copy field** to paste a reference into a text box. **Review refresh** pauses any automatic updates and opens another private preview. **Remove** reverts to a saved dynamic value in the document, or to fallback text.

| Example | Result |
| --- | --- |
| `{txt_venue_notices}` | All lines, with the original line breaks by default |
| `{txt_venue_notices#2?No announcements}` | The second line or the supplied fallback |
| `{rss_news}` | Titles and descriptions of the first five entries by default |
| `{rss_news#1}` | The first included entry |

Field names use lowercase letters and underscores in place of spaces. Blank lines, including a final empty line, count when selecting by number. Use a custom separator, or enter `\n` for a new line. The RSS count accepts 1 to 100 entries. Feed values are literal text. A downloaded brace expression never requests a file or evaluates another slide field.

## Keeping the display current

**Auto refresh** requires choosing an interval. This allows later changes to appear immediately without another preview. Local files can refresh every three seconds. Both local files and HTTPS sources offer 15 seconds, one minute or five minutes. Transfers run off the presentation thread, one automatic read at a time. Slow responses can increase the interval. **Stop auto**, **Lock** and **Clear all** stop updates. A failure stops updates for the affected source and retains the last published text.

## Visibility and limits

The 16 available fields are shared across projects during this session. Remove any private fields before opening another project. A matching field can display its value on any active output. Files, links and feed contents are not saved as project settings. Their published text may still be visible to screen capture, broadcasts or connected displays.

Only the operator can choose a file or a URL. Opening a show cannot add a source. Remote requests use HTTPS with system trust, no redirects or account sign-in and a 15-second deadline. There is no browser or HTML execution. RSS and Atom support is for public text content. Linked resources are ignored. Each source allows up to 4,096 rows and 64 KiB of text. RSS XML is limited to 2 MiB.
