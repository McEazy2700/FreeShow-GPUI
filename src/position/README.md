# Editing slide items

In **Edit**, click an item on the slide preview to give the canvas keyboard focus. Shift-click or Ctrl-click to change the selection. When several items are selected, drag any selected item to move the group.

## Resize and align

Drag a pink corner to resize in both directions, or a side handle to adjust one dimension. The opposite edge or corner stays fixed. Small boxes place their handles outside the content when space permits. Dragging beyond the preview continues to the slide edge. Press Escape during the drag to cancel it, or release the mouse and use Undo to reverse the whole gesture.

| Modifier | Moving a selected item | Resizing with a handle |
| --- | --- | --- |
| None | Align edges and centers | Align the dragged edge or match opposite slide margins |
| Shift | Snap to a grid of 20 design pixels | Preserve the aspect ratio |
| Ctrl or Command | Click to change the selection | Resize about the center |
| Alt | Bypass automatic alignment | Bypass automatic alignment |

Combine Shift and Ctrl or Command to scale proportionally about the center. Shift and Alt follow the upstream resize shortcuts. In older native builds Alt preserved the aspect ratio.

A cyan guide marks a slide center. A gold guide marks an aligned item or slide edge. Guides appear only while dragging and never go to the audience. A group uses its outer bounds for alignment. The editor skips guide targets with imported CSS transforms, preserves the original transforms and resizes a transformed selection proportionally. For a single [rotated item](../rotation/README.md), handles follow the visible outer rectangle. Click inside the tilted box to move the item. Clicking an empty corner of the surrounding rectangle reaches the item underneath. Groups still use source coordinates.

## Rotate items

Drag the orange circle above a selected item to turn it. The handle moves below the box when the top edge is close to the slide boundary. Angles within five degrees of a quarter turn snap into place. Hold Alt to turn freely.

For a precise value, type an angle in **Degrees** next to the text box buttons and press Enter or click **Set**. The editor accepts negative angles and fractions, rounds to hundredths and wraps at a full turn. **−90°** and **+90°** make quarter turns. **0°** restores an upright orientation.

For several selected items, a drag or a keyboard adjustment turns each item about its own origin by the same amount. **Set** gives every item the same absolute angle. The selection stays in place. An unsupported or protected item disables the controls for the selection. See [rotation support](../rotation/README.md) for the supported item types.

## Keyboard

| While the canvas has focus | Result |
| --- | --- |
| Arrow keys | Move the selection one design pixel |
| Ctrl or Command plus an arrow | Move ten design pixels |
| Alt plus Left or Right | Rotate by one degree |
| Alt and Shift plus Left or Right | Rotate by 15 degrees |
| Delete or Backspace | Remove the selected items |
| Escape or a click on the empty canvas | Deselect and return to the editor |
| Undo or Redo | Reverse or repeat a draft position change |

A held arrow counts as one movement. The editor retains up to 64 draft position steps. The keyboard uses the configured Undo and Redo shortcuts. A focused text input keeps its own editing shortcuts. Whole-slide Cut and Duplicate shortcuts are inactive while the canvas has focus.

**Apply changes** saves the draft. Changing slides or text boxes or removing an item can also apply pending changes. A removal is a project edit that you can undo. Edits to linked source items affect repeated occurrences. If a linked occurrence is protected in the active layout, the editor refuses to overwrite its items.

**Discard** opens a confirmation in the editor footer. Choose **Keep editing** or press Escape to cancel. Confirming drops the current draft, including uncommitted text and placement changes. It leaves existing project history intact.

## Layers

Open **Layers** in the right pane of **Edit**. The first row is the frontmost item. Click a row to select an item covered by another layer. Select several with Ctrl-click, Command-click or Shift-click. Click the **Text**, **Table** or **Position** tab beside Layers for the selection's controls. Double-click a text box or table on the canvas or in the list to focus the native editor beneath the slide.

Drag a row to the upper or lower half of another row. The pink line shows the insertion point. Dragging a selected row moves the entire selection in its original order. **Front** and **Back** move to the outermost available positions. The arrows move one position at a time. Locked, read-only, hidden and unsupported items retain their source positions. These rows cannot be selected for editing or unlocked from the list.

A reorder is saved immediately. When a pending text or position edit is valid, the editor saves it first. Undo once to restore only the layer order, or again to undo that earlier edit. Invalid drafts block the reorder. If you just created a new item, apply it before reordering.

The private X11 regression in `scripts/layers.py` uses a disposable project with a text box hidden behind an opaque image. It checks the exposed edge after a keyboard nudge, rendered colors after a real pointer drag, undo and redo, then text entry after a canvas double-click. The saved file must preserve the locked row, hidden row, duplicate item IDs and an unknown extension. Run it with the desktop test harness on an isolated Xvfb display.


The isolated X11 test `scripts/resize.py` checks all eight handles with real pointer events, modifiers, live guide pixels and their disappearance, movement beyond the preview, drag cancellation and both draft and project undo. It verifies that a locked reference item stays put and that Apply preserves its saved data.

The isolated X11 test `scripts/angle.py` checks the orange rotation handle, snapping, typed degree entry through Enter, multi-selection, protected items, draft undo and redo, and applied undo.
