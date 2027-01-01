# Variables

Open **Variables** in the bottom drawer. Choose a type, enter a name and select **Save & update**. Use **Copy field** on the card, then paste the field into a slide, overlay message or stage label. A name such as **Guest Name** produces `{$guest_name}`. Renaming a variable requires updating any fields that use its old name. Imported variable items linked by ID keep that link.

Changes to a live field appear as soon as you save the editor or press a card control. Changing the field does not take the slide again. Variables and their draw histories are saved in the project and included in project interchange files. Use project undo and redo to reverse or restore a change.

| Type | How to use it |
| --- | --- |
| Number | Set the value, default, step, minimum and maximum. Use **+** or **−** to count. **Reset** restores the default. |
| Text | Enter one or more lines. **Disable** hides the value without erasing it. Text can include [dynamic fields](../dynamic/README.md). |
| Text set | Add rows and columns. Select **Make active** in the editor, or use the card arrows. For a set named **Team**, use `{$team__name}` for the active Name cell or `{$team__name#2}` for the second row. `{$team}` shows all rows. |
| Random number | Enter named inclusive ranges. Each available number in each enabled range has equal probability. **Each number once** prevents repeats within a named range until reset. **Draw** displays the result immediately unless **Animate** is enabled. Switch between **Roll digits** and **Count to result** and choose 0.1 to 10 seconds. The final number is saved when drawn. The public set name and history update when the animation finishes. Use `{$ticket}`, `{variable_set_ticket}` and `{$ticket_history}` for a draw named **Ticket**. **Reset** clears history. |

**Protect** blocks edits, deletes and variable actions. Unlocking and deleting each require confirmation. Project and imported read-only locks still apply. Protection is an operator safeguard. It does not encrypt data or prevent editing the project file outside the app.

## Actions

Choose **Change variable** in the Actions drawer. Use `name | operation | value`. The value is optional for operations such as increment, reset and next. Review and arm the action before use.

- `Score | increment | 2`
- `Score | expression | ({$score} + 1) * 2`
- `Guest Name | value | Alex`
- `Guest Name | enabled | off`
- `Team | next`
- `Team | value | 2`
- `Ticket | randomize`

Expressions accept decimal numbers, parentheses and arithmetic operators `+ - * / %`. They cannot execute scripts. Number changes stay within the configured bounds, with up to six decimal places. Each project supports 512 variables and 8 MiB of variable data. A single variable can occupy up to 512 KiB. Text sets support 4,096 rows and 32 columns. Random draws support 256 ranges and 4,096 saved results before a reset.

## Local API

An operator who starts the [local API](../api/README.md) allows authenticated clients on this computer to change **existing simple Number and Text variables** in the current project. Changes update live and upcoming fields without advancing the show. Each changed value enters normal project undo history and is saved with the project. Repeating the same value does not add another undo step.

Send one JSON object per WebSocket message or authenticated REST POST. Use the connection's authorization header or the session password field. The `key` field selects the operation. GET requests cannot change variables.

Choose one selector. Use the `id` returned by `get_variables` for stable targeting. Alternatively, use a unique `name` or a one-based `index` in alphabetical order across all variables. The name comparison ignores case and treats spaces as underscores. Similar names never match automatically.

```json
{"action":"change_variable","name":"Score","key":"increment","value":2}
```

```json
{"action":"change_variable","name":"Guest Name","key":"text","value":"Maya"}
```

```json
{"action":"change_variable","name":"Guest Name","key":"enabled","value":false}
```

| Variable | Operation | Behavior |
| --- | --- | --- |
| Number | `number`, `value` or no key | Set a numeric value. Omit the value to restore the configured default. |
| Number | `increment` or `decrement` | Add or subtract the supplied amount. Omit the amount to use the configured step. The legacy `variableAction` field also accepts these operations. |
| Number | `reset` | The upstream API sets the number to zero. The native client enforces the configured minimum and maximum for all operations. Use `number` without a value for the same result as the drawer's **Reset** button. |
| Text | `text` or `value` | Set literal text. An empty string clears it. |
| Text | `enabled` or no key | Use a JSON boolean to show or hide the text. Omit the value to toggle. |

Finish any open edit or confirmation for the target variable first. Output lock, the Edit page, project locks and variable protection block writes. Imported extensions, linked sources, dynamic text, expression evaluation, random draws, text sets and configuration changes are unavailable through this command. Text cannot contain braces. The command body after authentication is limited to 2,048 UTF-8 bytes. Use `get_variable` with the ID or exact display name to check the result.
