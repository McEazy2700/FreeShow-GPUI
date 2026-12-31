# Selecting slides in Show

Use **Ctrl+click** on a slide to start a selection. A cyan check marks a selected slide. Pink still identifies the live slide. While the selection bar is open, ordinary clicks toggle membership without presenting. The output continues playing. Keyboard navigation and the presentation buttons still control it.

| Gesture | Result |
| --- | --- |
| Ctrl+click | Toggle a slide. On macOS the Command key also works. |
| Ctrl+Shift+click | Add the range from the last individual click, in either direction. |
| Shift+click | Leave selection and edit the clicked slide privately. |
| Ctrl+A | With Show focused and drawers closed, select the visible layout. The Edit menu and selection bar also offer this action. |
| Ctrl+D | Duplicate the selection and select the copies. |
| Delete | Ask to remove the selected occurrences. Choose **Remove from layout** to confirm or **Cancel** to keep selecting. |
| Escape | Leave selection after any open menu or focused input has been dismissed. **Done** always exits selection. |
| Ctrl+Z / Ctrl+Y | Undo or redo an entire operation. |

Shortcut assignments are configurable in Settings. A focused text field keeps its native shortcuts. The slide clipboard and single-slide drag commands are unavailable during selection. Use the selection bar or the Edit menu to move slides.

## Groups and repeated verses

Picking a group header includes all its children, even in Groups view. The count includes these children. Deselecting an individual child clears its parent's check and leaves the other children selected. In views that omit disabled groups, range selection and **All** skip those groups. Grid and Grouped show disabled entries so you can enable them.

- **Enable** and **Disable** affect the selected occurrences in this layout. Disabling a parent suppresses its children. Enable the whole group before trying to enable an individual child of a disabled parent.
- **Up** and **Down** move selected runs one step without reversing their order. A whole group moves through the layout. Individual children move within their parent.
- **Duplicate** inserts one block after the last selected group. Selected children alone are duplicated within their parent. Copies have independent slide definitions. Two duplicated occurrences of the same verse remain linked to each other. Each keeps its own timing, transitions, media and other layout options.
- **Delete** removes the selected occurrences and keeps at least one group. Deleting, moving or duplicating individual children in a repeated group separates the affected group's child list from other repeats. Existing child content stays linked. Other layouts and source media files remain untouched.

The operator keeps the current audience frame when the live occurrence is removed. Its position marker disappears until another take. Locking a show, layout, affected slide or item prevents editing. A failed edit changes neither the show nor its undo history. Selection itself is transient and clears on changing the show, layout, view or page.

## Verification

Run `cargo test --locked multiselect::` for layout, lock, selection, metadata and media tests. The isolated `operator_windows` scenario also checks a Ctrl-down click released without Ctrl, range selection, the live frame, shortcut dispatch, removal confirmation, undo and Shift-click editing.
