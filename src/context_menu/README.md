# Slide and project menus

Right-click a thumbnail in **Show**, or right-click a show in the project list. Opening a menu leaves the presentation, current show and private slide selection alone. The header identifies the target. Click outside or press **Escape** to dismiss the menu. The outside click is consumed, even over another thumbnail.

The menu stays inside the operator window and scrolls when space is limited. Use **Up** and **Down** to skip unavailable commands, then **Enter** to choose. Presentation shortcuts pause while the menu is open. A rename field keeps its text editing shortcuts.

## Slides

- **Edit slide** opens the private editor. **Speaker notes** selects the cue privately and opens Notes. Neither action presents it.
- **Select slide** or **Select group** adds to the selection. Right-click a checked slide to act on the full selection. Right-click an unchecked slide to target just that occurrence. See [Selecting slides](../multiselect/README.md) for group and range behavior.
- **Enable**, **Disable**, **Move earlier**, **Move later**, **Duplicate** and **Remove from layout** use the same checks as the selection bar. Moving a child stays within its parent group. A child of a disabled group must be enabled through its parent.
- **Make group unique** appears on a linked group, including when you right-click its child. The occurrence receives independent slide definitions and keeps its content, backgrounds, timing and child options. Other repeats and alternate layouts retain their existing links.
- **Copy slide** places the displayed slide text and an opaque clipboard reference on the system clipboard. Speaker notes and local media paths remain in the operator process.

## Project rows

- **Open show** selects the row without presenting. **Rename**, **Move earlier**, **Move later** and **Remove from project** address the specific row. Removal keeps the underlying source file. Confirm removal explicitly or choose **Cancel**. At least one show and one group must remain.
- **Mark played** adds a check to this project row. The native project and autosave remember the flag. Shared FreeShow `.project` exports omit it.
- **Add to favorites** and **Mark private in library** update the show’s library filters. Private items are excluded from **Active** and appear under **Archived & private**. This flag provides no access control. Project members, exports and enabled remote features can still include the show.

Use **Undo** to reverse a committed change. Menus close when the target document is replaced. A locked item can be viewed but its affected editing commands are unavailable.

## Checks

Run `cargo test --locked context_menu::` for placement, action availability, metadata persistence and linked-child handling. The isolated `operator_windows` test also covers dismissal, rename, selection, private targeting, confirmation, undo and retention of the live frame.
