# Arrange a service

In **Show**, the left column lists the current project's items. Click a title to select it privately. If you select a show from search or the controls, the list opens its section and scrolls to that row. Selecting an item does not present it. A separate output icon marks the item on screen.

## Move or remove items

- Drag one title onto another to move it to that position. Use the footer arrows to move the selected item by one place.
- **Ctrl-click** to mark individual rows. **Shift-click** marks a range from the last marked row or the selected show. Folded sections are skipped. A blue highlight and count identify marked rows.
- With rows marked, **All** or **Ctrl+A** marks all visible items. Drag a marked row to move the set together in project order. **Up** and **Down** shift the marked rows. **Enter** privately selects the first marked row. **Esc** or the close icon ends marking.
- **Delete** or the trash icon while rows are marked requires confirmation. The ordinary single-item trash button removes the selected entry immediately. **Undo** and **Redo** apply to the whole operation.
- Right-click a row for single-item commands, including **Duplicate project item**. You can also mark one row and press **Ctrl+D**. Duplicating retains its chosen layout, assigns a fresh occurrence ID and clears its played mark. It leaves section headings in place. The two copies can be edited independently.

Moving a show leaves headings and unsupported project entries in their original positions. When removing shows, the app retains those entries in their original sequence for export. Finish any draft section title before rearranging. A locked project, a locked affected row, a move across a locked boundary or an attempt to empty a locked section prevents the edit. The app also discards a drag if its source or destination changed in the meantime.

## Copy between projects

Mark the project rows you want to reuse and press **Ctrl+C**. Open the destination service. Under **Shows → Copied**, select the rows to bring over. Drag them onto a project row to insert before it or use **Add to project** to append the selection. Undo reverses the insertion as a group.

The copied list stays in app memory until you replace it, clear it with the cross beside **Copied** or quit. It skips archive categories and excludes private shows. See [Adding shows to a project](../catalog/bundle/README.md) for dependency handling.

## Limits

- The service must retain one show. Section headings cannot be dragged as blocks. A heading with no following show survives export but has no visible row.
- Project row selection is separate from slide selection. The system clipboard handles slide text. Use the Shows drawer for project rows. Files dropped directly from a file manager still use the regular import flow.
- Reordering leaves the live frame intact. Removing the live row detaches its navigation cursor and stops automatic advance. Even after Undo, take a cue explicitly to resume live navigation.
