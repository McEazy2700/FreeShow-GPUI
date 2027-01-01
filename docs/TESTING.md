# Native port verification

The comparison target is [FreeShow 1.6.9-beta.1, commit 9107f60](https://github.com/ChurchApps/FreeShow/tree/9107f605f925970dae4e52cb71cf4c1b4ffb4765). A green build certifies only the scenarios exercised on that commit. The Windows executable is unsigned. Keep a separate backup of the original service.

## Controller compatibility

Run `python3 scripts/api_coverage.py /path/to/FreeShow` against the version above to list action names missing from either the [local API guide](../src/api/README.md) or the corresponding dispatch and query sources. The current scan matches 168 of 168 upstream names. The script compares names only. The two upstream deletion actions, for instance, archive a locally approved copy and permit restoration. It cannot determine whether a device, protocol, payload or workflow is compatible. For example, a controller can take an approved camera preview live. Only the desk can open the camera. Test your controllers separately before using them in a service.

The [controller rehearsal](../scripts/live_api.py) starts the native app with a disposable project and a synthetic local scripture edition on an isolated X11 desktop. It enables the loopback API through the UI. A separate client [previews and applies project changes](../scripts/controller_edits.py), verifies stale requests and mismatched row identifiers are refused, creates a temporary show, edits its text and checks that removing both copies restores the project. It also checks live variables, played flags, timer edits, output lock, timeline seeks, arrangement changes, preview versus live scripture, zoom and clearing. It checks the green screen with pixel counts, compares reset frames byte for byte and reads projected words with Tesseract. It also verifies the original project file remains unchanged. These checks use REST on Linux. The Windows operator test calls the same dispatcher in process.

The [preview 19.1 Windows job](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53079789915) passed the four-show rehearsal, capture, stage privacy and operator checks. The published executable measured 38,921,216 bytes with SHA-256 `20ab9d1958a1cc455f1f60801116ef07bbc0c83e7a44c40eab3bc1d97b512817`. The first GPUI frame callback was detected at 256 ms with 50 ms polling. The working set three seconds later was 67.4 MiB. These figures come from one runner launch.

The [preview 20 capture job](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53081111680/job/164370818013) used synthetic audio to confirm H.264 with AAC, including a test pulse followed by silence. The decoder returned 48,128 frames at 48 kHz and 45,056 frames at 44.1 kHz. Physical microphone monitoring and long-term sync with an independent camera clock remain unverified.

The [preview 21 workflow](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53083261399) passed on Windows and Linux. The [downloaded executable](https://github.com/McEazy2700/FreeShow-GPUI/releases/tag/v0.1.0-preview.21) measured 40,843,264 bytes. Its SHA-256 matched both GitHub and the separate checksum file, `81fd3454663916837a0532850e4070a304abcdcf01de4759156c9428030ba011`. Windows detected the first GPUI frame after 241 ms with 50 ms polling and a 69.3 MiB working set three seconds later. Native output and recording kept the private cue note on stage only.

On Linux the same source passed 811 standard unit and integration tests and a separate 310-step operator exercise. A release build with Mesa software rendering passed 200 blocks of five navigation keys on a 5,000-reference show. Thread count held at 21. Resident memory measured 152.4 MiB at the start, peaked at 157.9 MiB and ended at 143.7 MiB. This 751-second exercise included OCR, input delays and concurrent compilation. It measures stability only.

## Native remote checks

The [Remote event tests](../src/api/remote_event.rs) use an actual WebSocket handshake on loopback, rejected credentials, a filtered initial project, zero-based navigation and publication of changed output. [Both native endpoints](../src/api/remote_tests.rs) exercise the project's command parser and a layout containing a disabled slide and a repeated first slide. The output state in that test is supplied by a fixture. It does not test the browser clients supplied with the original application.

## Release checks after preview 21

- For [preview 22](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53084761974) the downloaded executable was 40,801,792 bytes. It matched the published SHA-256 `c4feaf932f6b1867177bf5df5f7f6640a94f1d3bdd71a462d5661e4838865659`. Windows reported a frame at 278 ms and 69.8 MiB working set three seconds later. These are observations of one launch, with 50 ms polling. On Linux 838 standard tests passed. A separate debug run completed 310 desktop steps in 204.76 seconds. With the optimized build all 200 navigation blocks passed with 21 threads. Resident memory started at 144.9 MiB, peaked at 157.9 MiB and ended at 152.7 MiB. A debug controller rehearsal saw expired commands while other builds and tests were competing for CPU. The same checks passed on rerun. Overload behavior still needs testing.
- [Preview 23](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53086927604) passed both Windows jobs. Linux desktop checks failed because the new Icecast button displaced Captions. This stopped release publication. The fix keeps Captions beside Microphone and exercises the visible label for live and timed tests. Locally the 867 standard tests passed. The operator exercise timed out at step 294 under load. A standalone run of the same test executable passed all 313 steps in 141.36 seconds.
- [Windows encoder checks](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53088166127/job/164393307183) verified H.264 access units including two keyframes and 75 predicted frames. The independent decoder checked all 77 synthetic frames. Stereo AAC and timestamp interleaving also passed. This test does not exercise streaming to a provider, microphone hardware, network loss or long-term audio drift.

- [Preview 24](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53088166127) passed both Windows jobs including 886 standard tests. The 41,190,912-byte executable reached its first frame callback in 227 ms and reported 69.9 MiB working set after three seconds. The Linux captions test failed at the same point as preview 23, preventing publication. Testing the corrected button lookup under Xvfb gave 1,257 yellow pixels and 7,223 backdrop pixels. Timed SRT and VTT replacement, pause, seek and end of stream passed on the same Linux desktop.

- [Preview 24.1](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53088614130) passed all four jobs. The public x64 executable measured 41,190,912 bytes. Its SHA-256 `7dea291691c0f019bd397916e7e1c7ee01964dd3925c953ffd735bbe3f3530e7` matched the public checksum and GitHub digest. All eight assets matched their published sizes and digests. The Windows job passed 886 standard tests. One launch reached the first frame callback in 327 ms and used 69.7 MiB working set after three seconds. The dynamic grid comparison measured 1,193 µs with separate resolution and 133 µs with shared resolution. Search took 6,450 µs uncached and 1,714 µs with reuse. The H.264 test independently decoded all 77 synthetic frames. AAC checks covered 44.1 and 48 kHz. The full Linux desktop run included the corrected manual and timed captions checks.

## Operator controls after preview 24

The Linux workspace suite passed 948 tests, including the loopback Remote session. The desktop test for [Focus mode](../src/focus_mode/desktop.py) checks the output lock, changing shows and returning to the same panel arrangement. The [slide controls test](../scripts/slide_flags.py) clicks the timer marker and checks exact restoration with undo while the audience remains on the original slide. Both passed on private X11 desktops at 1366 × 850 and 1600 × 900. The [pane test](../scripts/panes.py) waits for the drawer edge to move and checks the restored project color strip. Comparing isolated pixels after collapse produced false failures with photographic slides.

On Linux the next editor revision passed 965 standard tests and 314 operator steps in 164 seconds. Its X11 rehearsal found an invisible trailing highlight on centered text. GPUI positioned the end of the highlight relative to the left edge of the containing line. The new drawing path positions the highlight in the same local coordinates as the glyphs. The [Remote desktop test](../src/controller/desktop.py) exercised two separate processes and an independent REST observer. It checked the live text, host lock, repeated occurrence, list selection, clear and close. The selected slide must be reset before the next test grants thumbnail access. The complete controller sequence passed after restoring that precondition.

## Preview 31 candidate

The Linux workspace passed 990 standard tests. Nine explicit integration or measurement tests were skipped by that command. The separate operator rehearsal passed all 315 steps in 183 seconds. The [typography rehearsal](../src/rich/desktop.py) measured a 236 × 85 px two-line title on an 800 × 450 audience. Its width increased to 289 px with tracking and 320 px with word spacing. Taller line spacing raised the height to 118 px. Automatic uppercase matched the pre-capitalized version pixel for pixel. The [font and highlight rehearsal](../src/inline/desktop.py) checked the saved selection and audience color. The [motion editor](../src/timeline/desktop.py) changed the private preview, retained the live audience image and reversed a curve edit with Undo.

[Preview 28](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53089828345) could not publish. The Linux poll rehearsal used an outdated menu position and clicked Focus mode. The new check reads the Interactions label before clicking. Lobby, open, private review, publish, hide and end passed in the local rerun. The optimized Linux executable for preview 28 passed its self-test and native dependency check at 51,983,832 bytes. Builds and checks on Linux do not verify Windows device drivers or external streaming providers.

## Additional desktop evidence

A Linux revision after preview 31 passed 1,013 standard tests and the separate 315-step operator test in 166 seconds. The following checks used private X11 desktops and disposable profiles. They preceded the final group palette, rendering refinements and Windows provider change.

| Scenario | Observation |
|---|---|
| [Show tags](tags-reopened.png) | Assigned two tags, filtered by both tags and a prefix, confirmed deletion, then used Undo and Redo. Reopening retained the selected tags and original project bytes. |
| [Keyboard navigation](../src/shortcuts/desktop.py) | Enabled the three switches and restarted. Typed 12, stepped forward and back across shows and took a slide by its initial. A disabled cue and locked output each kept the previous audience image. |
| [Scripture](spoken-review.png) | Used a synthetic local edition. French caption text and a typed range left the audience unchanged until explicit presentation. Checked the first and second verses. No live microphone or provider was used. |
| [Effects](effect-designer.png) | [Four audience samples](effect-isolation.jpg) show the initial frame, the same frame after a private edit, the newly presented effect and a blackout after Stop. The first two frames matched exactly. |
| [Paired controller](../src/controller/desktop.py) | The combined Remote and playback rehearsal passed on preview 31 with a private host and controller. An earlier revision reported HTTP 503 during a read-only observation under heavy build load. A successful rerun does not guarantee responsiveness under saturation. |

The [API inventory](../scripts/api_coverage.py) matched 168 of 168 upstream action names to local documentation and source. This is a vocabulary check. It does not establish matching payloads, permissions, results or behavior for every command.

## Windows regression reference

The [published reference rehearsal](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53079679160) checks the [preview 18 Windows binary](https://github.com/McEazy2700/FreeShow-GPUI/releases/tag/v0.1.0-preview.18) against a pinned SHA-256 digest. Its four shows passed. The rehearsal waits separately for the imported document, the audience transition and the stage notes. Each candidate also runs the same exercise on its own freshly compiled binary. Inspect the two jobs separately.

## Rehearsals

The [Windows rehearsal](../scripts/windows_rehearsal.py) runs the packaged executable on a disposable GitHub-hosted runner. It follows the startup test and temporarily assigns F6, F7 and F8 to audience, stage and clear. The test posts window messages to the new process, checks foreground and background contrast, the exact repetition of linked frames, highlighted stage notes, blackout, the last saved position and the original show bytes. Inspect the 34 PNG files in the Windows-rehearsal artifact. The Linux run separately checks words with OCR. Neither run exercises a physical keyboard or monitor.

[Four example shows](../tests/rehearsal/README.md) · [Audience and stage comparison](rehearsal.jpg)

On an isolated X11 desktop, `scripts/rehearsal.py` opens four separate services with disposable profiles. The 17 projected cues cover announcements, a pale reading background, a repeated bilingual response and [a generated FreeShow arrangement](outing.jpg) with linked parent and child slides. The disabled announcement must be skipped. The script checks the audience and the stage separately, verifies clearing to black and tests session recovery. `scripts/arrangement.py` selects Short, compares the three projected cues against the full layout, and checks that Undo and Redo preserve the live audience frame.

The [1,000-key run on 12b0ae4](rehearsal-soak.json) completed all 200 navigation blocks with 5,000 layout references in 464.85 seconds. The Linux debug build used software rendering. The thread count held at 21. Resident memory measured 186.7 MiB at the start and 199.0 MiB at the end. This test includes OCR, input delays and concurrent workloads. Use it to check stability rather than frame rate.

## Automated coverage

| Area | Evidence in this repository | Outstanding checks |
| --- | --- | --- |
| [First launch](welcome.png) | [Setup and guide](../scripts/welcome.py) checks keyboard selection, profile persistence, reopening and the [native walkthrough](guide.jpg). | Windows locale defaults and real assistive technologies. |
| [Slide image](still-preview.png) | The private save dialog returns a new [PNG](still-export.png). Check the rotated fill, glyph pixels and unchanged source. Authenticated JPEG access checks shape, layout mismatch and revocation. | Complex scripts, bitmap glyphs, print color management and custom output presets. |
| [Saved projects](project-folders.png) | A private profile contains a project nested in an older folder index. The test marks a template, confirms an update, reviews history, reopens the current copy and verifies that the original file remains unchanged. | Large collections on removable media and concurrent Windows operators. |
| [Project and library shows](show-sources.png) | [Native input test](../scripts/show_sources.py) for search, selecting a range, dragging shows to an insertion point, opening a saved list and copying rows across services. Checks undo, redo, unique occurrence keys and unchanged originals. | External library changes while the app is running, large library indexing on slow disks |
| [Object rotation](angle-typed.png) | [Rotation](../scripts/rotation.py) checks the [audience frame](rotation-program.png) for rotated text, image and polygon bounds, plus selection and undo. [Editor](../scripts/angle.py) checks snapping, typed angles, protected layers and group changes. | Variable fonts and per-monitor scaling on Windows. |
| Local playback permissions | [Live API](../src/api/playback/exercise.py) reviews silent audio, a saved playlist and still and motion media. Checks seeking, locked requests, effects, clearing and revocation. | Physical outputs and device switching during playback. |
| [Layer order](layers.png) | [Overlapping items](../scripts/layers.py) with selection through the list, arrow movement, reorder, undo, redo and direct text focus. Measures both the editing canvas and held program thumbnail. | Different display scaling, nonrectangular hit targets |
| [Order of service](project-rows.png) | A native pointer and keyboard test marks a range, moves items, confirms removal, checks two Undo steps, drags across a locked row, duplicates one show and verifies identical audience frames. | Multi-monitor drag across workspaces and screen readers. |
| [Canvas keyboard](position-nudge.png) | Ctrl+Right after a grouped resize moves both items by ten design pixels. Undo restores both bounding boxes before alignment and Apply. Focused-field and protected-item checks run in the operator exercise. | Layouts other than the tested keyboard and high-DPI hardware. |
| [Resize handles](resize-sibling.png) | [Pointer test](../scripts/resize.py) covers eight handles, symmetric and proportional changes, off-canvas movement, Escape, guide placement, Alt bypass, locked items, draft Undo and project Undo. | Touch, pen, mixed DPI and multiple monitors still need validation. |
| Slide item editing | [Position](position.png) uses real Ctrl-click, drag, resize, alignment and Undo on a text panel and a picture. [Image crops](crop.png) exercise 192 pixel samples including malformed crops. | High DPI and pen input on Windows. |
| Planning Center | [Synthetic plan](services.png) through the GTK file chooser, matching two local shows, one unmatched media item, omitted private description and Undo. Tests cover paging, fixed origin and malformed metadata. | No live Planning Center credentials used. |
| Positioned video | [Two crops of one moving source](positioned-video.png). Verified synchronized frames, lock, media visibility, retake and revocation. [Independent trims](video-trims.png) show a loop on the left and a held frame on the right. | Physical multi-output timing and hardware decoding. |
| Stage following | [Host and guest](stage-follow.jpg) on a private loopback connection. Verified separate permission, cue changes, speaker notes and Stop with chat still active. Compared current and next styled text thumbnails pixel for pixel before and after advancing. | Actual LAN performance, embedded media and complex slide previews. |
| Playlist exchange | [Browser](playlist-browser.png) with 12 playlists. Checks position, sorting, paging, idle playback and unchanged storage. Operator test includes local M3U8 import and export. | Other playlist producers and removable drives. |
| Audio cue processing | [Native panel](audio-effects.png) with synthetic PCM. EQ, compression, peak limiting, Apply, persistence, Bypass and lock. | Live speaker routing and long recordings. |
| Video recording | Windows Media Foundation encodes sample frames, checks video track, frame count, dimensions and refusal to overwrite. The [Windows capture test](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53064555347/job/164317322864) records a covered window and checks 100 decoded pixels across four colors, then tests loss of the source. The GPUI rehearsal rejects a stage window and stale recording settings. | Long services, audio and actual deployment GPUs. |
| Library backups | ZIP round trip restores shows, projects, stage layouts, settings and quiz definitions. Checks for skipped secrets, private material and refusal to overwrite an existing file. | Restore in upstream FreeShow and verify large real libraries. |
| Interactions | [Host rehearsal](poll.jpg) checks private review, publish, hide and end. [Native participant](join.jpg) uses a loopback host and tests choices, multiple selection, numbers, text, receipts and Leave. | Multiple physical clients and real network interruptions. |
| Text and RSS fields | [Local text source](text-feeds.jpg) with a native GTK picker in a private test session. Includes cancellation, index and fallback, automatic updates, replacing the text file, lock and removal. RSS, Atom and HTTPS responses use offline fixtures. | Live providers |
| Blur | [Edges, alpha and moving frames](blur.jpg) from `src/filters/visual_blur.py`. Tested increases in edge spread, reset, transparent input and changing video pixels. | 4K motion under heavy load |
| Color filters | [Stills, image item and moving video](filters.jpg) from `scripts/filters.py`. Tests include unchanged source colors, dimming, grayscale, combined filters, selective inversion and advancing video. | GPU and camera color management |
| Song exchange | [File menu](song-text.png) through a private test file chooser. Verified four formats, non-ASCII words, chord marks and omission of notes. | Third-party application versions |
| Calendar | Moved and cancelled occurrences, reimport, named zones, all-day events, timer protection and offline feed review. | Real hosted calendars and custom time zone definitions |
| Local settings | [Live performance graphs](performance.png) and [manual backup fields](backups.png). `scripts/settings.py` clicks to pause and checks the width of all seven fields in a fresh profile. | High DPI and long translated labels |
| S3 exchange | Signing examples, conditional writes, loopback requests, simulated responses, ZIP checks and migration review. | Live provider, permissions, outages and address compatibility |
| [Context menus](context-menu.png) | `scripts/context_menu.py` verifies right-click selection on X11. `operator_windows` tests dismissal, confirmation, edits, linked child copies and retention of the live frame. | Stylus, touch and extra mouse buttons |
| Slide buttons | [Armed project action](buttons.png) and `scripts/slide_buttons.py` cover press, release, locking and disarming on a native audience window. | Multi-touch, physical interactive displays |
| Captions | [Live text and backdrop](captions.png). The private draft and Stop images match byte for byte. Erasing the draft leaves the held frame unchanged. [Timed cues](timed-captions.jpg) cover native GStreamer playback, pause, seeks in both directions, replacing the source, WebVTT, end and replay. | Timed tracks with hardware video decoders |
| Camera boxes | [Synthetic frames](camera-items.png). The native window test checks private preview, two crops, no substitution for a screen source and full clearing on stop. | Camera privacy permissions, orientation and mixed display scaling |
| Metronome | Beat math, taps, metadata, action round trips, stage layouts and GPUI controls. Local CPAL test with an ALSA null sink. | Real click latency, connected audio devices |
| Weather | [Four synthetic forecasts](weather.jpg). Checks hourly temperatures, unit conversion, daily icons, attribution and an unpopulated offline item. | Live MET Norway endpoint and real location data |
| Paired stage chat | [Two operators](paired-stage.png) on a private loopback connection. Checked separate local notes, two-way messages, background receipt, Stop, unchanged audience and clean profiles. | Physical LANs and firewalls. |
| Stage messages | [Stage and audience](stage-chat.jpg). The presenter receives a private cue, clearing restores the stage, the audience pixels stay identical and no session file includes the message. | Physical multi-monitor routing |
| Clean launch | `scripts/startup.py` opens new English and Spanish profiles without input, measures the callback on the next frame, checks rendered pixels on the operator and sends the window manager close request. | Real GPU startup, driver changes, high DPI and other locales |
| Multi-selection | [Ctrl-click and range selection](selection.png) with three independent copies. Duplicate and undo must preserve the audience pixels and recover the exact original show in `scripts/selection.py`. | Touch input |
| Remote | [Live, browse and take](remote-navigation.png) against an isolated HTTP/1.1 host with 4,998 rows and one list transfer. `scripts/remote.py` checks first paint without a click and actual target index. | Venue network conditions |
| Media browser | [Browse and filter](media-drawer.png). Find the last file among 5,000 entries, attach it to slide two, then verify held, taken and undone colors. | Mechanical drives, missing removable disks |
| Chart exchange | [Four exported charts projected after reimport](exported-charts.jpg). Independent Python readers compare numeric data and categories against corresponding worksheet rows. | Live Office applications |
| Windows playback | [Windows job](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53054206290/job/164283545817) exercised native WinRT playback, pause, eight alternating seeks with pixel validation before resuming, loop wrap and end on a silent H.264 fixture. | Audio decoding, physical routing, vendor codecs |
| Operator and keyboard | The separate `operator_windows` process opens a temporary service, drives GPUI, checks linked edits, undo, redo, locking, disabled slides, views, autosave and clearing all layers. | Keyboard layouts, high DPI and screen reader behavior |
| Audience and stage | `scripts/visual.py` saves screenshots of both windows, checks text with OCR, examines colors and frame changes, and verifies stage notes stay off the projector. | Physical projectors, different scaling across displays, reconnecting monitors, frame timing under sustained load |
| File import | `scripts/import_visual.py` opens thirteen documents with the application executable. It reads audience text after each take, including repeated chorus order, PDF and PowerPoint pages and project layout overrides. | Large libraries from real installations, missing media, alternative encodings and unsupported formats |
| Export | [Projected results](export-checks.jpg) for a multilingual PowerPoint file with a table, QR and repeated slide and a four-page handout. Separate readers verify formatting, pagination and private text exclusion. | Microsoft Office edit mode, screen readers, printer drivers |
| Windows application capture | [Windows CI](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53051487301/job/164274709539) verified changing frames behind an opaque window and disconnection after closure. | Private windows, HDR displays, multiple GPUs |
| Document safety | Unit tests for simultaneous sessions, damaged primary files, unknown properties, project item order, media packing, failed imports, undo snapshots and atomic writes | Interrupted upgrades, storage exhaustion, long Windows paths, permissions and simultaneous editing |
| Timer and tracker display | [Four audience frames](indicators7.jpg) with group highlights, progress bars and rings. `scripts/indicators.py` checks 25%, 50%, 75% and 100% for both bars. | Real-time clock accuracy and multi-hour drift. |
| Audio visualizers | [Four ambient styles](spectrum.png) verified by color, position and motion. Three signal-only modes stay transparent on silence. | Microphone hardware, venue noise |
| Native shapes | [FreeShow and PowerPoint geometry](shapes7.jpg) compared at matched points, along with fills, dashed borders and a seam regression in `scripts/shapes.py`. | Custom PowerPoint geometry and transparent ramps. |
| Charts | [Seven native samples and clear](charts.jpg). `scripts/charts.py` checks colors, relative area, baseline, ring hole and zero totals. Unit tests exercise variables and imported grids. | Long labels and dense plots require operator review. |
| Drawing | `scripts/ink.py` drags the actual pen. The audience must restore identical pixels on undo and redo and ignore a second stroke when locked. | Tablet pressure and touch devices |
| Private video | `scripts/player.py` compares the audience before and during silent preview. It holds the preview, takes it live, checks image similarity and verifies the output stays paused. | Third-party hardware codecs, multi-hour playback and physical audio routes |
| Graphics and media | Synthetic silent H.264 fixture, one-shot auto-advance, independent text and media transitions, long and multilingual text, hidden layers, images, a decodable QR code, custom clock, and panel colors and bounds | Hardware codecs, multiple audio interfaces, hours-long playback, typography with missing fonts and complex scripts |
| Controls | Loopback UDP, command learning, persistence, output lock and prevention of echo. MIDI messages are tested in memory. A local simulated OBS WebSocket 5 peer checks authentication, command handling and status updates. | Physical MIDI ports, real OBS streaming and recording, reconnects and controller interoperability |
| Stage design, calendar and scripture | Layout, timer, scheduling, edition persistence and reference parser tests. The desktop scenario also edits a stage, runs a timer and opens a local edition. | Cross-time-zone scheduling, multiple editions side by side, large installed catalogs and existing stage libraries |
| Windows packaging | Release build and self-test, dependency and loader check, desktop scenario, packaged app startup, message loop responsiveness, normal close and SHA-256 | Testing the exact download on clean Windows 10/11 installations with different GPUs and audio devices |

[Private video preview and paused take](video-preview.jpg) · [Audience drawing, undo and redo](drawing.jpg)

## Reproduction

Run `cargo test --locked --workspace` with the media dependencies described in the README. The timing probes and desktop scenario are opt-in because they require different execution environments. Windows Actions runs the scenario as a separate process.

On Linux, run the following on an isolated virtual desktop. The desktop script injects input. Close any older instances on the test display first. Install zbar-tools for the QR verification. See the workflow for the complete Ubuntu package list.

```sh
cargo build --locked
xvfb-run -a -s "-screen 0 1366x850x24 -nolisten tcp" dbus-run-session -- bash scripts/desktop-test.sh /tmp/freeshow-visual
```

The workflow uploads the captured images and the application logs in the visual-results artifact. Files open under a temporary data directory to avoid modifying an operator's saved session. Screenshots from the initial Linux run are shown below.

![Spanish operator](operator-es.png)

![Show, stage, calendar and timeline windows](operator-checks.jpg)

![Audience samples](audience-checks.jpg)

![Stage samples](stage-checks.jpg)

![Text transitions, scrolling and imported documents](motion-and-imports.jpg)

## Extended navigation check

Run `python3 scripts/soak.py /tmp/freeshow-load target/debug/freeshow-gpui 20` with `FREESHOW_TEST_DISPLAY=$DISPLAY` inside an isolated Xvfb session with a window manager. [Saved sample](large-show.json). The test imports a 5,000-reference arrangement, navigates between both ends, checks audience text with OCR after every block, clears the output and requests an orderly close. It records process memory and thread counts in `soak.json`.

On the Linux debug build with software graphics, the initial 100-key run verified 20 blocks and held at 21 threads. Resident memory went from 172.4 MiB after opening the output to 183.0 MiB after 100 keys. This short run cannot establish long-term stability or predict Windows GPU memory use.

[The longer run](large-show-1000.json) used 200 blocks, 1,000 navigation keys and 5,000 layout references. In 452.42 seconds, all 200 OCR checks found the expected audience text and none detected the private note. The process stayed at 21 threads. Sampled resident memory started at 208.1 MiB, peaked at 210.6 MiB and ended at 199.4 MiB. This run used the Linux debug build on Xvfb with software rendering. OCR, window capture and key injection are included in the elapsed time.

## Remaining compatibility work

The native controller supports session invitations and a subset of the upstream Remote protocol. Verify with the intended host version and network. Check upstream API compatibility, provider and cloud sync, import and export formats, live capture, NDI, streaming integrations, translation coverage, accessibility, dynamic content, effects and per-item animation separately before relying on this port in a production event. The benchmarks in this repository do not establish end-to-end performance against the original application.


## Release compiler comparison

At commit 916845e, two Linux x64 executables used identical dependencies with a layout probe enabled for testing. The standard executable was 38,945,976 bytes. Changing the application crate alone to one code generation unit and size optimization reduced it to 37,305,528 bytes. Both passed the built-in self-test.

A balanced run alternated the configurations on one logical CPU. Each sample measured the median of 21 compiles of a 5,000-reference arrangement. The median across 24 samples per configuration was 1,559.5 µs for the normal build and 1,814.5 µs for the size-optimized build. This workload favored the normal compiler settings. Timing in a shared VM is noisy. Windows emits a different executable.

A second Linux build with only the code generation unit count changed to one weighed 38,196,024 bytes. In the first 24 paired samples it appeared 6.5% faster. Repeating 14 samples per setting on each of four logical CPUs gave results within 3% of the default on every CPU, with the default ahead on three. The release settings are unchanged.


## Export interoperability

Run these with fresh paths on an isolated Linux X11 test display. The independent readers use python-pptx, openpyxl and Poppler. The projector test uses the same display setup as `scripts/import_visual.py`.

```sh
out=$(mktemp -d)
FREESHOW_CHART_FIXTURE="$out/charts.pptx" FREESHOW_PDF_FIXTURE="$out/handout.pdf" FREESHOW_PPTX_FIXTURE="$out/deck.pptx" cargo test --locked --workspace
cargo build --locked
python3 scripts/chart_exchange.py "$out/charts.pptx"
FREESHOW_TEST_DISPLAY=$DISPLAY python3 scripts/chart_projection.py "$out" target/debug/freeshow-gpui "$out/charts.pptx"
FREESHOW_TEST_DISPLAY=$DISPLAY python3 scripts/exports.py "$out" target/debug/freeshow-gpui "$out/handout.pdf" "$out/deck.pptx"
```

The first two checks read exported text and editable PowerPoint structures independently. The last five read the projected text on three PowerPoint slides and two PDF pages after reimport. Disabled and private text must stay out of both documents. The test files contain synthetic material.

## Media drawer benchmark

Run `python3 scripts/media_benchmark.py OUT BEFORE AFTER 4 5000` on a dedicated 24-bit Xvfb desktop with the window manager and test display variables from `scripts/desktop-test.sh`. BEFORE and AFTER are paths to Linux release executables. The [raw data](media-performance.json) came from a 1366 × 850 display with two Mesa software rendering threads. Each pair alternates the order of two fresh application launches. The stopwatch runs from a synthetic keyboard event to a matching preview pixel, polled every 4 ms. The reported warm median uses all 20 reopen times per build. Each memory triplet in KiB measures the process before opening, 550 ms after the first visible preview and after the fifth reopen. The first-open delta is calculated per launch before taking the median. The hosted machine exhibited substantial timing variability, including multi-second outliers. These values apply only to this workload.
