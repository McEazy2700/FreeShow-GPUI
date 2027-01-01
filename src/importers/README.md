# Importing songbooks

Go to **File → Show library → Import songbooks**. Choose one or more local files. The review screen shows converted titles, skipped entries and warnings. **Keep a copy** adds a separate searchable library. **Cancel** discards the temporary copy. Neither operation changes the current project. Use **Add to project** or **Edit copy** on the shows you need.

| Source | Files and behavior |
| --- | --- |
| EasySlides | Select an `.xml` export with `Easyslides`, `EasySlides` or `EasiSlides` as its root. Each `Item` uses `Title1`, `Contents` and the positive `SongNumber`. Numeric markers, named section labels and blank lines start pages. The folder name stays in metadata. |
| Quelea | Select a `.xml` song or a `.qsp` ZIP containing individual songs. Each lyrics section becomes one slide in document order. Notes, credits, CCLI number, key and year are copied. Up to eight translations become editable, stacked text boxes alongside the original language. Review alignment and sizing, especially for long sections. Blank lines in translation text separate sections. The sequence stays in metadata. |
| MediaShout 5 | Select a `.ssc` or `.xml` file with a `MediaShout5_Document` root. Each text cue becomes a show. Its nonempty `Content/Element/Text` values become slides in file order. Title, author, copyright and CCLI number are copied. Access `.mdb`, playback order, stage headers, control commands, media and templates are unsupported. |
| VerseVIEW | Select a `songDB` XML file. Text or CDATA in `slide` followed by `slide2` is split at `<slide>` and `<br>` markers. Entries use their VerseVIEW category in the library. Credits and the `subcat` reference number stay with each show. |
| EasyWorship 6/7 | Select `SongWords.db` or `SongsWords.db` with `Songs.db` from the same Data folder. The importer pairs the SQLite `word.song_id` with `song.rowid`, reads RTF paragraphs and slide markers, and copies title, credits, copyright, CCLI number and layout notes. Without the title database, it uses the opening line. |
| OpenLP | Select `songs.sqlite`. CDATA verses, section order, page breaks, repeated sections, inline chord positions and author roles are converted. For individual OpenLyrics XML files use **Import shows**. |
| SoftProjector | Select an SQLite `.sps` songbook. Each block's first line becomes its heading. Song numbers, credits, tune and notes are copied. |
| Database backup | Select a ZIP containing the database files above in one directory. A backup with multiple copies of the same database is ambiguous and must be separated first. |
| SongBeamer | Select `.sng` files. Supports BOM-marked UTF-8 or UTF-16, Windows-1252, common English and German section labels, verse order and encoded chord positions. Translated lines stay together in source order. |
| VideoPsalm | Select a JSON songbook or a `.vpc` containing JSON. Handles bare property names, literal line breaks, inline chord text and repeated sections when the sequence maps to the supplied verses. |
| Labeled text | Select a UTF-8 or BOM-marked UTF-16 `.txt` file per song. Use separate heading lines such as `Verse 1` or `[Chorus]` and blank lines, `--` or `[---]` for slide breaks. This can carry text copied from Proclaim. Proclaim presentation backups are unsupported. |

For a single record in any of these four XML formats, **Import shows** also opens it directly. If there is more than one entry, use **Import songbooks** to review the whole file. Imported text is literal. Fields in braces remain text, and source themes, actions, IDs and media references are ignored. Empty or unsupported records appear in the skipped count. A malformed document or damaged archive stops the import.

Songbook XML accepts UTF-8 and BOM-marked UTF-16 up to 32 MiB per file. Direct `.xml` imports have an 8 MiB limit. DTDs and external entities are disabled. Quelea packs accept UTF-8 XML members with `.xml` or no extension, up to 8 MiB each and 256 MiB total. The importer reads them in memory without extracting files. Each record supports up to 1,024 slides and 1 MiB of text. A batch supports up to 512 categories.

**File → Export SongBeamer** saves enabled lyrics, metadata and chord annotations in the active order. It omits private stage notes and disabled cues. Visual formatting, media, automated actions and source application settings are outside this interchange. Use a FreeShow project export to retain presentation features.

Close the source application first. Active journals and WAL files can contain changes absent from the selected database. The reader rejects them and requires a clean backup. SQLite runs against a private copy with read-only access, a restricted table allowlist and finite query limits. It does not load extensions, follow linked media, or execute commands supplied in song text. Database copies are removed before review.

A batch supports up to 30,000 records, 16 databases and 512 MiB of source files. ZIPs are capped at 256 MiB of selected uncompressed content. Very large libraries may need to be split. Legacy non-SQLite databases, encrypted backups, schedule files and proprietary multimedia bundles are unsupported.
