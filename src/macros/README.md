# Slide buttons

Use **Ctrl+8 → Actions** to create or select a project action. Choose **Edit** beside its name, add the steps in order and scroll to **Audience buttons**. Choose a text box or another visible item on the current slide. Use **On press** for an immediate command or **On release** for a click that begins and ends inside the item. The assignment is stored in the original FreeShow item’s `button.press` or `button.release` field. Repeated occurrences of the same slide share these assignments. Use **Make group unique** first to edit only one repeat.

Use **Review** to inspect the entire command sequence. Choose **Arm output clicks** to enable that action for matching items on the audience display for this session. **Pin to Functions** enables the operator shortcut only. **Run once** performs the action without enabling future clicks. Take the edited slide again before using new assignments.

- The action runs only on left clicks in a live audience window. Preview and presenter windows do not run item commands. Wait for transitions to finish. Overlays, the drawing spotlight, hidden text and disabled cues block interaction.
- A press that changes the visible slide can cancel the release. Use one binding for navigation. A new action interrupts the current sequence.
- **Stop** in the top bar disarms the sequences. Locking output, clearing all, changing the project, or opening the slide editor or timeline also disarms them. Unlocking does not rearm them.
- The native action interpreter accepts only supported local steps. Check the [project action controls](../../docs/buttons.png) and rehearse before connecting the audience display. Anyone who can click the audience window can invoke the actions you armed.
