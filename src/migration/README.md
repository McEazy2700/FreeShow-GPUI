# Bring a FreeShow library into the native operator

Choose **File → Show library**. You can work from an existing data folder or an offline FreeShow backup. If the original application is open, save your work there before starting. The native operator reads a snapshot and does not synchronize later changes.

1. Choose **Documents / FreeShow** for the standard data location, **Copy library folder** for another location, or **Backup ZIP** for a FreeShow backup. For a folder, choose the parent containing `Shows` and `Config`. Selecting either of these subfolders also works. Choosing a folder of standalone `.show` files imports those shows without a project tree.
2. Review the temporary copy. Check the source, counts, example titles, project folders, skipped files and warnings. Empty or incomplete projects remain in the library. They may need repairs in the original application before they can open. **Cancel** discards the temporary copy.
3. Give the copy a distinctive name and select **Keep a copy**. Each import creates a separate library, even if you reuse a name. This leaves the current service and live outputs alone.
4. Open **Projects** and select a folder. **Home** lists projects filed at the root. **All** searches across nested folders. Turn on **Archived and private** to include archived projects or private shows. Select an item to inspect it. **Open service copy** first backs up the current session. **Add to project** brings an individual show into the service as a copy.
5. Reopen **Import report** to inspect the original migration summary. **Add copy** on an overlay adds it to the current service. Templates, stage layouts and themes go into their corresponding native libraries. Select a stage layout or theme separately to use it. Unsupported resource types can fail validation without replacing existing items.
6. If a backup contains compatible operator settings, **Apply to operator view** adopts the slide view, current service column count and supported panel sizes. **Use language** changes the operator language. Review the displayed full color, label, number key, first letter and project navigation preferences separately. **Apply general settings** changes only the listed switches. This can change which keys present slides. Missing or malformed entries preserve your current preferences. Importing a backup alone leaves the operator controls unchanged.

## Back up a saved library

In **File → Show library**, select a saved library and choose **Back up library…**. Review the private and archived show counts and choose **Save new ZIP…**. Use a new local filename. The app writes a temporary archive first and refuses to replace existing files. Restore with **Backup ZIP** and check the report before keeping a copy.

The ZIP includes saved shows, project folders, quiz definitions and supported library settings and assets. It can contain private notes, actions and local paths. Keep it somewhere private. Interaction history, participant connections, machine settings, media files and unsaved service changes are excluded. Save the service separately and keep copies of the original media.

## What to check before presenting

- Rehearse every imported service. Check slide order, linked show arrangements, backgrounds, audio, timers and automation. Review imported actions before taking cues live.
- Keep the original media available. Import copies show documents and supported configuration. It does not copy audio, video or image files. A moved library can relink eligible files by their path inside its local `Media` or `Audio` directory. An unverified link may point to an existing external asset. The review avoids probing arbitrary external paths.
- Private shows are initially filtered out. A saved service can still refer to them. Show notes, private material and project actions remain part of the local copy.
- The operator indexes non-deleted projects and folders from `Config/projects.json`. Missing parents and cycles are reported and filed under Home. Duplicate show IDs and invalid shows are skipped. A project missing a referenced show cannot be opened as a complete service.
- Portable groups, output styles, timer definitions, calendar entries, project templates and selected metadata settings are preserved for reference. They are kept in `portable.json` inside the new catalog snapshot. They do not start schedules, devices or live controls. The app does not import account stores, hardware configuration or server credentials. Import scripture files separately in the Scripture drawer.
- Library folders normally store portable settings in `Config/settings_synced.json`. Per-machine settings usually live elsewhere and may only be available in a backup. The importer ignores data paths inside settings files.

## Supported inputs and limits

Current backup ZIPs use `SHOWS/*.show`, `PROJECTS.json`, `SYNCED_SETTINGS.json` and optional `SETTINGS.json`, `TEMPLATES.json`, `OVERLAYS.json`, `THEMES.json`, `STAGE.json` and `EVENTS.json`. Older backup folders and ZIPs containing `SHOWS_CONTENT.json` are supported. For a single exported `.project` file, use **Open project**.

A library supports up to 50,000 shows and 2 GiB of documents. Individual shows and configuration stores are limited to 32 MiB. Legacy combined show tables are limited to 128 MiB. A preview needs temporary disk space for the normalized documents and the library copy. ZIP members are checked for size, checksum, duplicate names and unsafe paths. Review and publication use generated filenames. Archive paths, project titles and imported IDs never select a destination on disk.
