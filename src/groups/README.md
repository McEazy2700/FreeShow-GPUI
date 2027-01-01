# Manage groups

Open **Settings → General → Manage groups** to add a global group, edit its name, color, shortcut or template, or move it up or down. Choose a color swatch or type a six-digit hex value. Use **Save group** to keep the change. Removing a group or resetting the palette requires confirmation. Reset restores FreeShow’s eight presets and automatic numbers, keeping the shortcut preview preference.

- **Groups → Global** adds a new slide in Edit. A linked template applies only to the new slide. If that template is loading, missing or ambiguous, no slide is added. Retry after loading or select a different template.
- **Quick edit** uses the same palette and links new, unambiguous group headings to their preset IDs and colors. Quick edit does not apply group templates.
- **Auto numbers** distinguishes separate groups with the same display name in active layout order. A linked repeat gets a parenthesized occurrence number. Children follow the parent.
- **Preview shortcuts** shows the next available target in slide captions. In Show, press a group letter to take the next enabled linked parent live. Shift and the letter go backward. Existing operator and slide bindings take priority. For example, B usually controls slide text until you reassign it. Group shortcuts accept one letter.
- Group settings are local to the current profile in `groups.json`. Changes to preferences do not rewrite shows or presentation output. Slides linked through `globalGroup` use the current palette for their operator captions and revert to stored labels and colors if that preset is removed. Renaming a slide’s local group in Edit disconnects the preset. Imported slides with no global ID retain their local labels.

The palette supports 128 groups. Invalid, oversized or unsafe preference files remain untouched. Repair the file and restart to reload. Profile settings are separate from project undo.
