# Exporting song text

Open the show and select the layout you want to share. Choose
**File → Export song text**, select a format and pick a new local filename.
FreeShow captures the arrangement when you open the save dialog. The
background writer checks the extension, adds it if you left it out and
refuses to replace existing files.

| Format | Use it for | Import behavior |
| --- | --- | --- |
| Plain lyrics (`.txt`) | Section headings and enabled words, without chord marks | Import as text. Blank lines separate pages. |
| Text with chords (`.txt`) | A readable FreeShow-style text sheet with inline chord marks | Plain text readers display the brackets. Choose ChordPro for editable chord positions on reimport. |
| ChordPro (`.cho`) | Inline chord editing, overlapping marks and section labels | Import as ChordPro. Repeated sections become separate pages. |
| OpenSong (`.xml`) | Song library exchange with a presentation order | Import as OpenSong. Repeated sections and child pages share references when their enabled slides match. |

The chord editor's **Export ChordPro** uses a snapshot including pending
edits. The File menu follows the normal editor Apply behavior. You can also
use the existing **Export OpenLyrics** and **Export SongBeamer** entries.

## Content and limits

* Exports follow the active layout, including repeated sections and enabled
  children. They omit disabled slides, hidden and private items, stage and
  arrangement notes, widgets, media and device settings. Several text boxes
  on a page become successive lines. Text styles, slide backgrounds, timing
  and animations require a FreeShow show or project file.
* These formats use UTF-8. Text and ChordPro have a 4 MiB limit. OpenSong
  has an 8 MiB limit. The export rejects excessive annotation positions and
  files over 100,000 lyric lines. Blank rows are normalized. OpenSong trims
  outer whitespace and maps section names to unique presentation codes.
* Bracket-only lines can be mistaken for section headings in a plain text
  file. Use ChordPro to keep literal brackets, directives, or comment-like
  lyrics. Its escaping keeps lyric characters separate from instructions.
* OpenSong lines use aligned chord labels. A label needs room for at least
  one space before the next one. If positions collide, or text contains
  underscores, opening brackets, tabs or pipes that OpenSong treats as
  markup, use ChordPro. A failed conversion leaves the destination untouched.
* Title and supported credit, copyright, key, catalog and CCLI fields are
  included in structured files. Review the public lyrics and attribution
  before sharing.

Run `cargo test song_export::tests` to check privacy filtering, arrangement
order, XML escaping, Unicode positioning, extension validation, protection
against overwrites and round trips through the app's importers. Test data
uses synthetic text and position markers.

For the desktop test, use the same disposable 1600×900 Xvfb session and
profile setup as `scripts/desktop-test.sh`. With Python Gio bindings and
dbus-daemon installed, run
`/usr/bin/python3 src/song_export/desktop.py OUTPUT_DIR target/debug/freeshow-gpui`.
This clicks the File menu entries in the native app, checks suggested names
through a private test file portal, and verifies the four resulting files.
Only the path selection dialog is simulated.
