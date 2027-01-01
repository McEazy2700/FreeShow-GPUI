# Native operator languages

Choose **Settings → Language** to change operator labels. The selection is saved in the active profile. Buttons and registered input hints update immediately. Existing text, selections, slide content, metadata, show and timer names, media paths and exported files remain unchanged. Labels without an upstream equivalent stay in English. Long help text, runtime messages and some specialized controls still use English.

See [First launch and clock preferences](../welcome/README.md) for the startup dialog and per-profile clock settings.

## Adding labels

- Use a static English caption for a standard operator button. The `ButtonLabel` implementation translates only `&'static str`. Owned `String`, `&String` and `SharedString` values pass through unchanged. Keep user data in an owned string or shared string, including when it matches an English label. Convert a borrowed show name with `.to_owned()`.
- Use `locale::tr("Static label")` for other operator UI text. Localize static parts of a formatted caption before interpolation. Never translate an entire string containing user data or an audience-facing string.
- Pass the value and a static placeholder separately to `field`. The language manager tracks weak input handles and refreshes only the placeholder.
- Check for ambiguous terms. The calendar's “Show” button uses the upstream verb, while the Show menu uses the presentation noun.

## Reproducing the language packs

Use the same local ChurchApps/FreeShow checkout that supplied the original language files.

```sh
python3 scripts/import_languages.py /path/to/FreeShow
python3 scripts/import_languages.py /path/to/FreeShow --check
```

The generator reads `src/frontend/utils/languageData.ts` for the list and display names, then `public/lang/*.json` for each language. It looks up short source labels through a prioritized list of upstream sections, reviewed aliases and explicit action/subject pairs. The scan determines dictionary candidates only. Rendering decides which static labels are eligible. Repeated English values are omitted from localized files, and English uses direct static strings. Only the active language dictionary is loaded at runtime.

The unit tests check every pack, unknown languages, untranslated labels, and collisions between captions and user data. The desktop operator exercise switches to Spanish and back, checking the persisted choice and verifying that a native input and the active show retain their original content.
