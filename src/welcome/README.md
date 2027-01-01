# First launch and clock preferences

Launching without documents opens **Welcome to FreeShow** for an unused local profile. A previously used profile opens directly, as do document launches, the standalone remote and parallel or recovery sessions. The setup check runs before the session writer creates files. An old standalone session lock can be ignored only if the new instance acquires the lock and has no saved session.

## Keyboard and mouse

- Press **Enter** on first launch to accept the displayed choices. **Tab** and **Shift+Tab** move among Get started, Language, Use 24-hour clock, Data location, Quick start guide and Restore previous data. **Space** or **Enter** activates the selected control.
- The language list uses **↑**, **↓**, **Home**, **End** and first-letter search. Press **Enter** to choose. The setup labels preview the choice immediately. The 31 local language packs work offline.
- **Escape** closes an expanded picker or folder panel. On first launch, it returns focus to Get started. When reopening setup from Settings, it cancels the draft.
- **Get started!** saves the language and clock choices to the current profile. The top-right import icon saves these choices and opens the local backup ZIP picker. The library review step lets you inspect the backup before importing. Cancelling the picker leaves the current library in place.
- **Data location** shows the active profile directory. Choose **Local profiles** to save preferences and open [profile management](../profiles/README.md). Select a profile for the next launch. This keeps the running service and its data in place.

Later, open **Settings → Language** to switch languages, toggle the 24-hour clock directly or reopen setup via **Data location**. Save confirms choices in the reopened dialog. The close icon discards them.

## Quick start guide

Select **Quick start guide** in the welcome header or press **G** with the language list closed. This saves your setup choices and begins the walkthrough. **Get started!** opens the desk directly. Replay the tour anytime from **Help → Quick start guide**.

The 16 steps cover projects, the service order, the drawer, search, categories, creating a show, the slide grid, media, output preview, the audience display, clearing layers and editing. The guide highlights native controls on the operator desk. It previews the Projects list, Shows drawer and File menu without opening files, changing the project, advancing a slide or clearing a layer. Clicking a highlighted control advances the tour. To use that control, finish or skip the tour first.

| Action | Input |
| --- | --- |
| Next step or finish | Right arrow, Enter, Space, Next or click the desk |
| Previous step | Left arrow, Backspace or Previous |
| First or last step | Home or End |
| Leave immediately | Escape or Skip |

Going back from the first step exits. A tour launched from Help returns to Help. The walkthrough does not pause an ongoing service. Independent operator commands can interrupt it, and active media or automation can continue. The tour is local, opt-in and never appears on the audience or stage display. Its progress is discarded on exit.

The steps follow FreeShow’s `components/guide/guideSteps.ts` and use local `guide`, `guide_title` and `guide_description` translations. The native guide points to **File → New show from text…** and the Media tab for local content. It does not search the web or demonstrate by presenting and clearing slides. Localized variants use short menu paths for steps which differ from the original. Tests cover all 16 steps, language coverage, masks at three window sizes and the live cue and window identities while navigating with both synthetic output windows open.

## Display and storage

On Windows, the initial clock setting comes from the signed-in user's hour preference. Other platforms estimate a region default from the first available value of `LC_ALL`, `LC_TIME` or `LANG`. The C locale defaults to 12 hours. Existing installations with no clock preference retain 24-hour display.

Each profile stores the operator language code in `language.txt` and the clock choice in `clock.txt` as `12` or `24`. The app reads only short regular preference files and writes each file atomically. Setup does not rewrite existing show content. Changes affect standard digital slide clocks, stage clocks, event displays, weather times, API chat and usage history. Custom formats, date-only items, explicit 12/24-hour slide formats and analog clocks keep their own formatting. Schedule entry still uses 24-hour values. Elapsed times, exported reports and machine timestamps keep their existing syntax.

## Differences and checks

The native dialog dims the desk, uses language codes beside most names and keeps the website tip as text. It uses managed profile folders instead of relocating the data directory to an arbitrary path. Some help text and error messages are in English.

Verify the bundled text against the pinned local FreeShow checkout with `python3 src/welcome/import.py /path/to/FreeShow --check`. Omit `--check` to regenerate it. Tests cover draft navigation, local translations, explicit clock formats, midnight and noon, independent profile preferences, launch eligibility and link handling. For a manual first-launch check, start an empty test profile with no documents, press Tab twice, Space, Escape and Enter, then relaunch and verify the saved clock choice in Settings.
