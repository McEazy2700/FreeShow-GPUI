# Native operator languages

Choose **Settings → Language** to change operator labels. The selection is saved in the active profile. Buttons and registered input hints update immediately. Existing text, selections, slide content, metadata, show and timer names, media paths and exported files remain unchanged. Labels without an upstream equivalent stay in English. Long help text, runtime messages and some specialized controls still use English.

See [First launch and clock preferences](../welcome/README.md) for the startup dialog and per-profile clock settings.

## Adding labels

- Use a static English caption for a standard operator button. The `ButtonLabel` implementation translates only `&'static str`. Owned `String`, `&String` and `SharedString` values pass through unchanged. Keep user data in an owned string or shared string, including when it matches an English label. Convert a borrowed show name with `.to_owned()`.
- Use `locale::tr("Static label")` for other operator UI text. Localize static parts of a formatted caption before interpolation. Never translate an entire string containing user data or an audience-facing string.
- Pass the value and a static placeholder separately to `field`. The language manager tracks weak input handles and refreshes only the placeholder.
- Check for ambiguous terms. The calendar's “Show” button uses the upstream verb, while the Show menu uses the presentation noun. The animation editor uses `locale::slide_motion()` for the motion effect, while a presentation page uses `tr("Slide")`.

## Reproducing the language packs

Use the same local ChurchApps/FreeShow checkout that supplied the original language files.

```sh
python3 scripts/import_languages.py /path/to/FreeShow
python3 scripts/import_languages.py /path/to/FreeShow --check --report
python3 src/locale/test_import.py
```

The generator reads `src/frontend/utils/languageData.ts` for the list and display names, then `public/lang/*.json` for each language. It looks up short source labels through a prioritized list of upstream sections, reviewed aliases and explicit action/subject pairs. The scan determines dictionary candidates only. Rendering decides which static labels are eligible. Repeated English values are omitted from localized files, and English uses direct static strings. Only the active language dictionary is loaded at runtime.

The unit tests check every pack, unknown languages, untranslated labels, and collisions between captions and user data. The desktop operator exercise switches to Spanish and back, checking the persisted choice and verifying that a native input and the active show retain their original content.


## Coverage audit

The local language packs include 31 languages. This pass grew the English key list from 392 to 594 entries. The built-in audit counts distinct literal captions at a few recognizable call sites. It only measures whether a source mapping exists. Per-language availability varies with upstream contributions.

| Directly identifiable static captions | Previous keys | Current keys |
| --- | ---: | ---: |
| Main menu tuples | 31 of 54 | 52 of 54 |
| Labeled buttons with literal icons in `ui.rs` | 16 of 48 | 30 of 48 |
| Literal `tr` calls | 60 of 76 | 70 of 76 |
| Literal field hints with numeric row counts | 30 of 114 | 51 of 114 |

These samples overlap and exclude expressions, helper wrappers and live content. The counts are a snapshot of the source tree and can change when operators gain new controls. The unmatched menu entries are ChordPro and OpenSong file types. The scripture browser keeps “Verses” in English because the available short “Verse” translation describes a song section. Input hints include technical formats such as `YYYY-MM-DD` and URLs, which stay literal. Remaining untranslated help, validation messages and specialized controls require context-specific localization.

The compiler preserves surrounding navigation arrows, spacing, format names and file extensions. Where upstream lacks a whole caption, some controls combine separately reviewed terms with a middle dot. If a required term is missing, includes placeholders, markup or unsafe direction controls, the complete English caption remains. Unchanged British and Zambian English phrases also retain the application's original wording. The report distinguishes available captions, including identical words, from distinct localized entries in each generated file.

The compiler reads local source files and the original language packs only. It never receives a project, operator profile, clipboard, or user-entered text. The Rust tests run each known caption as an owned name under every locale. The operator test also switches language while an input's value exactly matches its placeholder.
