# Local profiles

Use **Settings → Profiles** to keep separate services on one computer. **Default** always opens the original FreeShow GPUI data directory. The first launch leaves existing files in place.

1. Enter a name and choose **Create profile**. A new profile starts with the built-in example service and standard preferences.
2. Choose **Use next launch** on that profile. **Current** identifies the open service, and **Next launch** identifies the saved choice.
3. Close the application normally after the service and launch it again. To cancel a pending change, select **Use next launch** on the current profile.

Creating a profile leaves the startup choice alone. Changing the choice leaves the running service, autosave destination and live outputs alone. All windows and background workers in the same process keep the same data directory until exit. **Reload** refreshes the list if another window made changes.

## What stays separate

Each profile gets its own session, previous projects, show library, imported assets, planning data, templates, scripture, language, display preferences, color themes, shortcuts and control mappings. Connections and session credentials stay subject to their existing opt-in behavior. Choosing a profile does not start a server, transfer credentials or run an action. Linked media, external files and explicit exports can still be shared.

These profiles organize data for a single operating-system account. Anyone with that account can select a profile, read its files or change the next selection. Use separate operating-system accounts for privacy. FreeShow's role permissions, login passwords and profile actions are outside this feature.

## Storage and recovery

The original data directory is typically `%LOCALAPPDATA%\FreeShow-GPUI` on Windows, `$XDG_DATA_HOME/FreeShow-GPUI` or `~/.local/share/FreeShow-GPUI` on Linux, and `~/Library/Application Support/FreeShow-GPUI` on macOS. Back up the whole directory while the app is closed.

The optional `profiles.json` stores the next choice and up to 64 names and generated identifiers. Each additional profile lives in `profiles/<id>` under the original directory. Profile names are display labels, limited to 48 characters. The app never uses a name as a path. A separate `profiles.lock` protects updates. Saving replaces the registry atomically after checking that its contents still match the open list.

If the selected directory is missing or is a link, the app opens **Default** with a warning. Restore the original directory from a trusted backup and use **Reload**, or choose a different profile for next launch. If the registry is malformed or incompatible, the app preserves it and disables changes until the issue is resolved. Restore a compatible registry from backup with the app closed. The profile manager never deletes a profile or migrates existing data.

Tests use isolated temporary roots. The operator exercise creates a profile, makes a launch selection, confirms that the active paths and live slide remain unchanged, and restores the default choice.
