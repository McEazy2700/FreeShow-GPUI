# Adding shows to a project

In the Shows drawer, choose **All shows** for the local library or **Copied** for rows copied from a project. Filter or sort the list, then use Ctrl-click to toggle individual rows or Shift-click for a range. **Add to project** appends the selected rows in the order shown. Drag the selection onto a project row to insert before it. The existing row keeps its section heading and any attached items.

To use an individual saved service as the source, open Projects with the arrow beside the service name. Click the pencil beside a copy and choose **Shows** in the inspector heading. The original service stays open.

Search covers titles, authors, numbers, categories and opening text. With the search field focused, use the arrow keys to highlight a row. Shift extends a range. Enter adds the highlighted rows. With no selection, Enter highlights the first result. Click the sort label to cycle between source order, title, number, modification date, creation date, last use, author and slide count. Click the adjacent arrow to reverse the order. Library copies indexed before the number and date fields were added may need a fresh import to populate those columns.

Each new row gets an independent occurrence key. It keeps its selected arrangement, slide content, notes, scheduling metadata and custom fields. The played mark starts clear. The source project’s headings, unsupported hidden rows, unrelated definitions, timeline and project settings stay behind. Editing a copy leaves the source unchanged.

## What happens to linked resources?

- The copy includes referenced categories, templates, effects, overlays, actions, variables, tags and local media settings. Identical definitions at the same ID can be shared. Conflicting IDs get a new ID and the copied links are updated, including nested actions and variable fields in formatted text.
- Local media paths remain links. A missing local file can be relinked later. The copy does not move files or download media.
- When a show action targets a specific row by ID or position, include that target exactly once in the selection. Name-based actions still resolve by name. Check these after copying into a project that has duplicate names.
- A protected project, ambiguous action target, missing required definition, dependency cycle or conflicting variable name stops the whole operation. Resolve the reported issue before trying again. The destination keeps its previous state.

A batch can contain up to 64 MiB of serialized shows and dependencies. The combined native project is limited to 20,000 service entries, 250,000 active slide occurrences and 256 MiB. Separate size limits apply to exported FreeShow files. For large libraries, select only the shows needed for the service.
