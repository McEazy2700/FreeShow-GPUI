# Slide buttons

Use **Ctrl+8 → Actions** to create or select a project action. Choose **Edit** beside its name, add the steps in order and scroll to **Audience buttons**. Choose a text box or another visible item on the current slide. Use **On press** for an immediate command or **On release** for a click that begins and ends inside the item. The assignment is stored in the original FreeShow item’s `button.press` or `button.release` field. Repeated occurrences of the same slide share these assignments. Use **Make group unique** first to edit only one repeat.

Use **Review** to inspect the entire command sequence. Choose **Arm output clicks** to enable that action for matching items on the audience display for this session. **Pin to Functions** enables the operator shortcut only. **Run once** performs the action without enabling future clicks. Take the edited slide again before using new assignments.

- The action runs only on left clicks in a live audience window. Preview and presenter windows do not run item commands. Wait for transitions to finish. Overlays, the drawing spotlight, hidden text and disabled cues block interaction.
- A press that changes the visible slide can cancel the release. Use one binding for navigation. A new action interrupts the current sequence.
- **Stop** in the top bar disarms the sequences. Locking output, clearing all, changing the project, or opening the slide editor or timeline also disarms them. Unlocking does not rearm them.
- The native action interpreter accepts only supported local steps. Check the [project action controls](../../docs/buttons.png) and rehearse before connecting the audience display. Anyone who can click the audience window can invoke the actions you armed.

## Run actions from a local controller

A controller with the local API password can run an approved action repeatedly. A run can change live output, start media attached to a slide or save variable edits. Review all steps, including nested actions, before granting access. Relative steps such as **Next slide** use the current selection.

1. Start the [local API](../api/README.md) and connect a trusted controller.
2. In **Ctrl+8 → Actions**, choose **Review** beside a named project action. Read the expanded steps, then choose **Allow API control**. This enables that one action for all authenticated clients in the current API session. Repeat for each action you want to share, up to 32.
3. Keep the desk on **Show**, **Actions**, **Action history** or **API**, with the timeline stopped. Request `get_actions`. Each row includes the ID, name, `apiApproved`, `apiEnabled`, `apiRunning` and `canRun`. Wait for `canRun` before starting a sequence. This list omits the steps and arguments.
4. Send one command at a time over authenticated WebSocket or REST POST. Replace the sample ID and name with values returned by the desk.

```json
{"action":"get_actions"}
```

```json
{"action":"run_action","id":"opening"}
```

```json
{"action":"name_run_action","value":"Opening lights"}
```

```json
{"action":"toggle_action","id":"opening","value":false}
```

Use `value:true` to re-enable an approved action, or omit `value` to switch its state. Disabling stops the remaining steps of that controller run. The client can re-enable it until you choose **Revoke API** beside its name. This switch affects controller runs for the current session only. Project files, **Pin to Functions**, slide triggers and **Arm output clicks** keep their own settings.

**Stop** in the top bar interrupts the sequence and disarms all actions. Stopping the API withdraws controller access and stops pending controller steps. Locking output, opening Edit or Timeline, or changing projects also clears permissions. Leaving a supported view or starting a timeline interrupts pending controller steps. Already executed steps keep their effects. Use Undo for saved variable edits.

### Compatibility and limits

- Use the ID for duplicate names or projects with more than 256 actions. Name matching requires a unique full name and ignores ASCII case. There is no fuzzy lookup or dynamic name substitution.
- Only a named root action receives access. An expanded nested action needs separate approval to run directly. Disabled, conditional, recursive or unsupported chains cannot be armed. The native interpreter accepts up to 128 expanded triggers and eight nesting levels.
- The controller supplies an ID or name and, for toggling, an optional boolean. Clients cannot supply steps, replace destinations, or override values. Variable steps use the same protected local number and literal text writer as `change_variable`.
- Only one sequence can run. An API call cannot replace the operator's run or start a sequence during review. Starts must be at least 40 ms apart. Requests queued before approval or the latest toggle are rejected.
- A successful run request starts the sequence asynchronously. Check **Actions** for errors if a target becomes unavailable. The desk stops on an execution error and disarms the actions.

## Review actions

Choose **Action history** in the Functions drawer or the Actions panel to
see what the desk accepted. The Functions drawer shows the newest group.
Opening the history keeps an approved sequence running. **Clear history**
removes the list. Use **Stop** in the top bar to cancel sequences.
See [Action history](../action_history/README.md) for coverage and privacy.
