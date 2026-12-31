# Live slide items

In **Edit**, find **Live items** and add a **Timer**, **Events** list or **Progress** tracker. Each item gets its own controls. Use **Top**, **Middle**, **Bottom**, **Corner** or **Round** to change its position and size. The color swatches set the item color or tracker accent. Use the delete button beside the item number to remove it. Project undo and redo apply.

The editor and slide previews resolve these items against the selected slide. Taking the slide freezes its item settings and the show used by its progress tracker. A timer can keep counting and a calendar list can refresh without taking the slide again. The same fields work in overlays. The Stage designer can show a text summary in a slide preview or the visual item with **Keep style**.

## Timer

Choose **Auto** for the first running timer or use the button beside it to cycle through named timers. Start and pause timers in the Timers drawer. A clock or event target follows the local clock. If a timer is unavailable, a saved project definition can provide the value.

- **Time** displays the current duration. **Hours** controls whether hours are folded into minutes. **Pad** keeps leading zeroes.
- **Bar** and **Circle** use the fraction between the low and high counter values. A countdown empties and a count-up fills. **Ring** opens the center of the circle.
- Warning and overtime colors apply to the time display. Warning flashing alternates colors on the native clock tick. Clock and event timers without a numeric range are best used in **Time** mode.

## Events

Lists include ongoing and upcoming calendar entries. Recurring events appear in chronological order. All-day entries omit the time. The list can also display a location and notes. Review calendar content before taking an Events slide live.

- Use **Events −/+** to set the number of entries. **All** shows up to 128 results.
- **Days −/+** selects a relative start day. Zero starts at the current time. Other offsets start at midnight.
- To choose a fixed date, select **Load** on an item and enter a local date such as `2027-05-07 18:00`. Leave it blank for the relative start day.
- An optional time window such as `21:00-02:00` includes events overlapping that period, crossing midnight when necessary. Leave it blank to keep listing upcoming days.
- Select **Apply dates** on the intended list. The date fields are shared by the event lists in the editor.

Displaying an event never executes its calendar action. Native calendar recurrence uses the same engine as the Calendar page. Additional saved project events are read as dated entries.

## Progress

**Number** and **Bar** use the current slide position and layout length. **Groups** highlights the current song section. **Initials** shortens group names and **Children** shows progress inside the active group. **Project** follows shows in project order. Cycle through the name and available metadata fields to choose the label. Long lists keep the current position in view.

The native reader accepts FreeShow `timer`, `events` and `slide_tracker` items, including older `timerId` references. A saved Planning Center value can be displayed. This widget does not initiate an external Planning Center session.
