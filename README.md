# FreeShow GPUI

A native Rust / GPUI port of [ChurchApps FreeShow](https://github.com/ChurchApps/FreeShow). This is an experimental, incomplete preview. Keep your original FreeShow library backed up. Rehearse with your own shows before using it live.

[Download Windows x64 previews](https://github.com/McEazy2700/FreeShow-GPUI/releases) · [Windows builds](https://github.com/McEazy2700/FreeShow-GPUI/actions/workflows/windows.yml)

![Operator view](docs/operator.png)

## Try it

Download the unsigned `FreeShow-GPUI.exe` from Releases. Use Windows 10 or 11 x64 with a Direct3D-capable graphics driver and the Microsoft Visual C++ x64 runtime. Check the adjacent SHA-256 file with `Get-FileHash .\FreeShow-GPUI.exe`. The feature descriptions below track the current source. Older previews may lack features. The interface runs directly in GPUI. It has no Electron, WebView or browser rendering dependency.

1. Start with the example service or use **File → Import shows**. Choose FreeShow `.show` files, images, PDF, PowerPoint (.pptx or .ppsx), OpenLyrics, OpenSong, ChordPro, or UTF-8 and UTF-16 text with blank lines between slides and optional group headings like `[V1]`. You can also import a folder of shows or drop files onto the operator window.
2. Select a show on the left. Click a slide to send it live. **Ctrl+O** opens the audience window. Choose the monitor in Settings before opening the output. Double-click the output or press F11 there for full screen. Ctrl+Shift+O opens a separate stage view with notes, current and next slides and a clock.
3. Shift-click a slide to edit without taking it live. Choose a text box, change its content or style, and use **Apply changes** or Ctrl+S. The output holds its current frame until you send the slide again. Edits to repeated slides affect all linked instances. Drag shows or slide groups to reorder them. Use Layout to repeat groups. The view button below the slides cycles through Grid, Simple, Groups, Grouped, List, Lyrics and Text. Drag the pink border in Edit to reposition a text box or its bottom-right corner to resize it. Hold Shift to snap to a 20-pixel grid.
4. Export a separate `.show` copy with **File → Export show**. In Show mode Ctrl+S saves the service as a native `.fsproject` document. The app autosaves applied changes under `%LOCALAPPDATA%\FreeShow-GPUI\session.json`. Opening another project or creating a new one archives the saved session under **File → Previous projects**. Keep separate backups, including your media.
5. Click the service title to edit the event date, notes and section heading above the selected show. Use Calendar to schedule local events. Use Timers to run a count up, count down, target time or event timer.
6. Open Stage to edit and save a separate layout for presenters. Use Functions → Timeline to record cue changes or build a timed sequence. Settings → MIDI and OSC opens the device and mapping controls.
7. Open Scripture to import local OpenSong, Zefania, OSIS or Beblia XML. Select an edition, search by text or passage and select verses. Use Add to prepare a show or Add & present to send it to output. Only use media and texts you have permission to present.

![Editing a slide while the output holds its original content](docs/edit.png)

| Shortcut | Action |
| --- | --- |
| Left, Right, Space | Previous or next slide |
| Home, End | First or last slide |
| L, B | Lock output, hide or restore slide text |
| Period | Clear all |
| F1, F2, F3, F4, F5 | Background, text, overlays, audio, next slide |
| Ctrl+F | Search titles, authors, slides and notes. Enter selects the first match. Enter again sends it live. |
| Ctrl+N, Ctrl+I | Create or import shows |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut or paste a slide when the operator has focus. Text fields keep their own clipboard commands. |
| Ctrl+Z, Ctrl+Y | Undo or redo applied project changes |
| Ctrl+O, F11 | Toggle audience output or full screen |

## Compatibility

- **Shows** use the original `[id, show]` JSON convention. The reader handles active layouts, linked groups, child slides, disabled states, timers, speaker notes, basic styles, positioned boxes and local images. The source JSON is retained for export. Inline color, font, weight, italics, underline and strikethrough runs render natively. Edits preserve surrounding runs and retain line metadata where possible. Inline sizes and per-line alignment are laid out at design resolution and painted at the output scale. Verify complex script shaping across styled spans. The preview renders at 16:9 and approximates CSS and font metrics.
- **Transitions** support cuts, fades, crossfades, directional slides, scaling, fly, blur, spin and seven easing curves. Individual text boxes can override the transition when entering, leaving or changing slides. Scrolling text supports four directions. Spin uses glyph outlines with a fade fallback for unsupported glyphs. Blur is sampled. Text and media have separate timing settings. For text boxes, In delays the appearance after a take and Out delays the exit after switching slides. Both are in seconds. Change these on the right in Edit. Layout actions support clearing layers, playing local media and advancing at the end of a clip.
- **ProPresenter** import supports legacy XML and ProPresenter 7 binary slides, including text and selected arrangements. Check the import notice and compare each slide before presenting. Bundles, advanced effects and playback actions are unsupported.
- **OpenLyrics** export under File writes enabled text and chord annotations to XML. Keep the original .show to retain its full layout and actions.
- **Projects** can be opened from FreeShow `.project` JSON or an archive with `data.json`. Supported packed media are extracted to the local imports directory. Limits are 64 MiB of project JSON, 128 MiB per packed asset and 1 GiB of extracted media per project. Unsupported project entries can be skipped. Export FreeShow project writes a JSON copy with shows and their media references. Choose **File → Export project with media** to include supported assets in a packed archive. Keep a copy of the original project until you have checked the exported archive. The built-in night background is specific to this port.
- **Existing libraries** open through File → Show library. [Review a folder or backup ZIP](src/migration/README.md) and save a separate copy. Follow the report to inspect missing files, browse project folders and selectively adopt supported settings. Media can still point to the original locations. Keep a backup of those files. Sync, credentials, external service activation and hardware settings are excluded.
- **[NDI® video output](src/broadcast/README.md)** is experimental and disabled by default. On Windows, install the official runtime separately and review the primary audience output before enabling sharing. The sender transmits opaque video only. No receiver or live network test has been performed. NDI® is a registered trademark of Vizrt NDI AB. [Visit ndi.video](https://ndi.video/).
- **Outputs** can route up to 15 audience windows and a stage window in Settings. Pick a display, size and presentation mode for each, then choose which layers to include. Audience styles can override the aspect ratio, position, type and colors independently, including scripture settings. Test display reconnects before a live event.
- **Session recovery** keeps the previous autosave in File → Previous projects → Autosave.fsproject. This snapshot updates on the first edit of an existing project and at most once per ten minutes of subsequent editing. If another instance owns the session, your changes go to a separate Parallel file there. If the primary session cannot be read, the app attempts the backup, preserves the original, and saves further edits to a Recovery file. These files contain project data and links to media.
- **PDF** imports up to 48 MiB locally. The reader rasterizes pages into PNGs, with full-page and two-page layouts and split views for tall or very wide pages. Text on these slides is part of the image. Verify embedded fonts and uncommon drawing features.
- **Operator layout** supports dragging either side panel boundary and the top edge of an open drawer. Double-click a boundary to reset that size. Under Settings → Themes, preview an operator palette or create a custom one. Themes do not change slide or stage colors.
- **Organization** under File or Shows supports categories, favorites, smart searches and project folders. A named copy snapshots the project, with local media still linked by path.
- **Language** in Settings selects among 31 language and regional options from FreeShow. Coverage is partial. The main menus, workspace tabs and common operator labels have translations where available. Missing labels fall back to English and presentation content is unchanged.
- **Shortcuts** can be changed in Settings → Keyboard shortcuts. New installations use the FreeShow function keys. Existing sessions retain the earlier preview defaults until changed. A layout can also bind a letter to a slide. Typing inside a text field suspends presenter commands.
- **Overlays** support stacking, timed display, locking, editing, text messages and .fsoverlay import and export. Preview imported cards. Video, web and camera items within an overlay and custom overlay actions have limitations.
- **Draw** offers pen, shapes, erasing, pointer and zoom tools. Ctrl+Z and Ctrl+Y undo or redo annotations while Draw is open. Ctrl+S saves to the local drawing library.
- **Tables** can be imported from CSV, TSV, PowerPoint and existing shows. Edit individual cells or paste a rectangular range. Merged PowerPoint cells are flattened and mixed fonts within a cell are approximated.
- **Chords** are stored separately from projected text. In Edit, use the chord editor to change symbols or transpose the current box or show. Stage can display and transpose chords independently. ChordPro export uses the active layout. Use .show for a full-fidelity copy of the source data.
- **Actions** in Functions can run reviewed sequences of local commands and waits. Open a project action or slide occurrence, review its steps, then run once, pin it or arm that occurrence. Stop from the header. Locking output or editing the project disarms the sequences. Unsupported and conditional sequences cannot run. Simple slide flags such as clearing a layer still take effect when the slide is presented.
- **OBS Studio** connects to WebSocket 5 through Functions → OBS. Enable the server in OBS and use the loopback address and server password. A private LAN IP requires wss and a trusted certificate. The client does not save the password. Scene switching affects the live OBS program. Streaming and recording changes require a second click.
- **Widgets** include QR codes, analog and digital clocks. The editor can add and remove these items. QR generation is offline. Verify codes at audience viewing distance. The renderer supports styled boxes, rounded corners, outlines and image fitting.
- **Quick edit** opens from Edit → Quick edit. Create a show with File → New show from text. Preview group headings, slide breaks and translations before applying. The editor handles up to 5,000 slides and 2 MiB of text. It links exact repetitions and protects locked slides.
- **Audio outputs** under Settings assigns separate playback devices to video, audio cues and both playlist decks. Changes apply when playback starts. If a saved destination is unavailable, select a new one or choose the system default. Only GStreamer providers with stable device IDs support explicit selection on Linux. Physical device switching and disconnects still need testing.
- **Playlists** live under Audio → Playlists. Use the two independent decks for local tracks, auto advance, shuffle, looping, fades and crossfades.
- **Player** (Ctrl+9) previews a local video privately with sound off. Pause, jog, and save time markers, then select Take live to use that frame as the audience background. Existing slide text and overlays stay visible. A paused take holds its frame. Use the live controls to resume or unmute. Closing the drawer cancels a private preview. It does not stop live playback. Embedded website, YouTube and Vimeo players are unavailable.
- **Live** (Ctrl+0) lists capture sources and opens the private preview. Use Stop capture to release the source.
- **Motion backgrounds and audio** use Windows MediaPlayer and Direct3D 11 on Windows, or GStreamer on Linux, in the application process. Codec availability depends on the system. Background video starts muted and looping. Choose Clip in the Media drawer for a one-shot video with sound. The play button in the drawer goes live immediately. Choose Attach to slide in Audio to cue a track. In Edit, use Next after media for automatic advance when the linked video or standalone track ends. The Media and Audio drawers provide play, pause, seek, mute, loop and volume controls. Video is scaled down to fit 1920 × 1080.
- **[Local API](src/api/README.md)** in Settings → FreeShow API is disabled by default. Start it with a password and connect on loopback with a raw JSON WebSocket and a bearer token, or use Socket.IO 4 WebSocket transport with a password in handshake auth. Select Start WebSockets + REST to accept authenticated JSON requests on ports 5505 and 5506. Supply the password in the Authorization bearer or X-API-Key header. The operator lock and Edit mode prevent remote changes. Stop the API to disconnect its clients.
- **LAN remote** is off by default. On the host select Functions → Start LAN remote → Copy address. On another desktop select Functions → Connect to host or start the same executable with `--remote`. Paste the address in the native GPUI controller to see current and next slide text, advance, go back or clear. Home and End jump to the first and last slide. B toggles slide text. The connection sends JSON over unencrypted HTTP. Anyone with the address can use it. The earlier browser client has been removed. Use a trusted private network and stop it after use. This controller has its own protocol.
- **Static PowerPoint import** accepts .pptx and .ppsx presentations. Verify cropped images, themes and text wrapping. Linked pictures, video, SmartArt, charts, rotations and animations may be skipped or approximated.
- **Windows monitor capture** is available from Functions → Camera → Scan monitors. Choose a monitor and confirm preview. It can show private documents, notifications, and the operator itself. Check the preview and click Take live to present the screen behind the slide text. Stop capture from the top bar. This captures video only. Physical capture and display reconnection need hardware tests.
- **Live cameras** use the Camera page under Functions. Scan for devices and start a preview. Take sends a new frame to the audience. Stop releases capture. Test with the actual camera and Windows privacy settings before a service.
- **Project timecode** under Functions → Timeline → Project can follow or send MIDI timecode and linear timecode, and follow MIDI clock. Scan and select the port or audio device, check the frame rate and direction, then arm. Stop & disarm releases it. LTC capture requires explicit microphone activation. Follow the [timecode setup notes](src/timecode/README.md). Keep the timecode signal isolated from speakers and audience feeds.
- **Calendar exchange** supports local .ics files, named time zones and common recurrence rules. Imported events cannot trigger live actions. URL synchronization, custom time zones and detached recurrence overrides are unsupported.
- **[Variables](src/variables/README.md)** stores text, counters, choices and draw results in the project. Copy a field to a slide or overlay and update its value without advancing the show.
- **[Scenes](src/scenes/README.md)** can layer overlays over the live presentation or replace the program on selected outputs. Preview the combination under Functions → Scenes and choose Take to apply it.
- **[Effects](docs/effects.jpg)** (Ctrl+Shift+E) includes 23 FreeShow presets rendered with native GPUI shapes. Choose a preset for a private preview. Adjust speed, opacity, layering and duration. Save stores those settings locally. Take live starts a snapshot of the chosen effect. Stop effect removes it. Particles and gradients approximate the original motion. Custom effect creation and arbitrary effect items remain unsupported.
- **[Dynamic text](src/dynamic/README.md)** includes `{show_name}`, `{slide_number}`, `{layout_slides}`, `{slide_group}`, `{meta_author?Guest}`, `{time_hours}:{time_minutes}`, named timer values and imported project variables. The editor retains the placeholders. Text, overlays and stage labels can use project timing, numbered scripture and metadata fields. Online and file-backed values require supplied data. Expressions never request a remote URL or open a file.
- **Remaining differences** include advanced rich text and dynamic content, advanced animation and effects, network video input, original remote clients, cloud sync, external providers, localization and full library migration. Scheduling, templates, scripture and automation have limited controls. Hardware MIDI devices have not been tested. Check imported shows manually before use.

## Desktop tests

[Verification matrix and screenshots](docs/TESTING.md) · [Audience](docs/audience-checks.jpg) · [Stage](docs/stage-checks.jpg)

On a dedicated X11 display with Vulkan, a window manager, Python, Pillow, XTest, ImageMagick, Tesseract and xwininfo, use `FREESHOW_TEST_DISPLAY=$DISPLAY python3 scripts/visual.py /tmp/freeshow-results target/release/freeshow-gpui`. The script sends keyboard events to that display. Use an isolated Xvfb session to prevent interference with normal work. It opens operator, stage and audience windows, takes screenshots and checks text, color, motion, speaker notes and clearing behavior. Test projects and sessions use a temporary directory.

## Performance

On the [Windows x64 runner for d261386](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53040072533), the release executable was 28,463,616 bytes. The operator's first GPUI frame callback was observed after 268 ms with 50 ms polling. The working set was 65 MiB three seconds later. A separate pixel check verified the operator at 1024 × 697. The median for 5,000 references was 1.752 ms. These measurements are specific to the runner and do not time the first audience frame.

The slide grid and service order render visible rows. Repeated references share parsed layers, audience text and notes. The operator, audience and stage share immutable slide snapshots. A background writer coalesces pending autosaves and replaces the session atomically. The video decoder has a single pending frame slot.

On Linux, the release build compiled a layout with 5,000 references to three source slides. Each run used 21 compilations. Across five paired runs pinned to the same CPU, the median of the run medians dropped from 5.689 ms (9a245ac) to 1.701 ms (c4043e9), about 70% less time. This is a synthetic layout benchmark. It does not measure end-to-end speed or compare against the Electron app. To measure the current code on your machine, run `cargo test --release --locked layout_benchmark -- --ignored --nocapture`.

## Build

Use stable Rust and Cargo. Windows builds use the MSVC x64 toolchain and Windows SDK (including fxc.exe). On Linux install the GPUI build dependencies, including a C/C++ toolchain, libxcb, xkbcommon and xkbcommon-x11 development libraries and a Vulkan driver. Linux builds additionally require GStreamer and ALSA development files (on Debian, `libgstreamer1.0-dev`, `libgstreamer-plugins-base1.0-dev` and `libasound2-dev`). Install the plugins for the media formats you use. The media test uses a synthetic, silent H.264 test pattern. Windows N editions may require the Media Feature Pack.

```sh
cargo test --locked --workspace
cargo build --locked --release
cargo run --locked --release
```

GitHub Actions requires a Windows build, unit tests and executable self-test. Two required desktop checks exercise operator workflows in GPUI and confirm that the packaged executable opens, responds and closes. Run the first check in a desktop session with `cargo test --locked operator_windows -- --ignored --nocapture --test-threads=1`. It uses a temporary session directory and does not access your library. Passing builds produce an artifact. A version tag starting with v publishes a preview release with the standalone executable and checksum.

## Credits and license

GPL-3.0-only. Based on [FreeShow 1.6.9-beta.1](https://github.com/ChurchApps/FreeShow/tree/9107f605f925970dae4e52cb71cf4c1b4ffb4765) by ChurchApps and contributors. This independent rewrite uses FreeShow's icon, language dictionaries, theme, data conventions and SVG paths from its frontend icon set. Material icons by Google are provided under Apache 2.0. See LICENSE and docs/Apache-2.0.txt. The example service and night background are original.
