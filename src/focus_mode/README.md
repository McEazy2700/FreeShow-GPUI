# Focus mode

Open a project and choose **View → Focus mode** or press **Ctrl+Shift+F**.
The drawer closes and the center becomes a continuous view of the project.
Opening Focus leaves the audience image unchanged. A new service starts at
the first show. When already presenting, the operator keeps the selected
show and any pending automatic advance.

* Scroll through the project or select a show on the left. Scrolling only
  changes the position shown in the Focus header. The arrows there move to
  the previous or next show. Selecting a heading does not take a slide.
* Click a slide to present it. A click in another show selects that exact
  occurrence before taking the slide. Repeated slides keep their original
  positions. The normal output lock, disabled slides and cue actions apply.
  The pink outline identifies the live slide. Blue marks the selected slide.
* Use the view button to switch between the normal seven slide views.
  In tiled views, use minus and plus to change thumbnail size. Columns and
  view mode use the normal project and operator preferences.
* Read section notes and layout notes in the list. The right pane contains
  the selected cue and layout notes below the program preview. Notes stay on
  the desk unless shown by a separate stage or presentation item. Long notes
  are abbreviated here. Links remain plain text.
* Local media and overlays appear as their native project cues. Unavailable
  imported entries appear in order as read-only labels. They cannot launch
  external applications or open links. Video playback starts through the
  normal take path.
* Press **Ctrl+T** to hide or restore the side panels. Use **Exit Focus** or
  **Ctrl+Shift+F** to return to the ordinary grid with panels visible.
  Editing, selecting multiple slides or opening another page also ends
  Focus. Escape retains its ordinary live shortcut behavior.

The app indexes project entries and cue rows when the project, view or
column count changes. GPUI builds only the visible rows and a small margin.
A stale click on a replaced or moved show cannot take a different occurrence.
Focus mode is temporary and independent of the saved show.

## Checks

Unit tests in this folder exercise repeated and disabled slides, project
sections, linked orders, layout notes, view changes and stale targets. The
operator test exercises locking, panel toggles and page changes in a
disposable project. For a rendering check, use an isolated 1600×900 Xvfb
display configured like the repository desktop tests. Run the following
from the repository root with the app built for Linux.

```sh
/usr/bin/python3 src/focus_mode/desktop.py OUTPUT_DIR target/debug/freeshow-gpui
```

The script creates a temporary project and profile. It compares the actual
audience windows before and after a locked click, a cross-show take, a panel
toggle and exiting Focus. It sends real keyboard and pointer events, so run
it only on the isolated test display.
