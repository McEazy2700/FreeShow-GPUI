# FreeShow GPUI · preview 15 verification

[Source at 81a905b](https://github.com/McEazy2700/FreeShow-GPUI/tree/81a905b492979b33e33fe419769024a446376641) · [GitHub Actions](https://github.com/McEazy2700/FreeShow-GPUI/actions/runs/53068875156) · [Download](https://github.com/McEazy2700/FreeShow-GPUI/releases/tag/v0.1.0-preview.15)

**Use for rehearsal only.** This is an unsigned native Rust and GPUI preview. Full FreeShow compatibility is outstanding. The app requires Windows 10 or 11 x64, Direct3D, Media Foundation and the Visual C++ x64 runtime. Use a copy of your projects, keep backups and rehearse with the actual venue equipment.

[Download the full verification archive](https://raw.githubusercontent.com/McEazy2700/FreeShow-GPUI/verification/preview-15/docs/results/preview-15/Verification.zip) · [Launch samples](pairs.json) · [Navigation samples](soak.json) · [API gaps](action-names.txt)

## Windows x64

The 38,241,280-byte GUI program was built with MSVC. A Windows runner observed the first GPUI frame callback after 273 ms at 50 ms polling intervals. Its working set measured 66.8 MiB three seconds later. Driver, machine and system load affect both figures. The operator, audience, stage and recording images are from Windows. The remaining test images in this archive are from virtual Linux desktops.

- Windows Media Foundation produced an H.264 video track with the expected frame dimensions and sample count. Capture passed three recordings of a covered window and a source-loss check. The independent audience capture and decoded recording differed on four foreground mask pixels with 1,944 bright pixels in the reference.
- Playback covered seeking, subtitles, trimmed loops, paused and held frames, replacement and completion. The recording path captures one audience feed without sound.
- The median layout compilation time for 5,000 references was 1.592 ms over 21 runs. Resolving fields in 24 thumbnails fell from 1.371 ms to 0.145 ms with shared lookups in a paired native test.
- For recording, the SSSE3 conversion path took 0.889 ms versus 2.491 ms for scalar conversion at 1080p and 3.549 ms versus 9.437 ms at 4K. These are conversion times only. They exclude GPU readback, encoding and disk I/O.

## Presentation checks

643 standard Linux workspace tests passed. Nine other tests are separately invoked hardware, display or benchmark checks excluded from that count. Two operator runs completed all 256 steps. The four rehearsal shows provided 17 audience cues. Automated checks read projected words and stage-only notes, compared repeated frames, checked blank output on restart and verified the source files remained unchanged.

- The announcement skips a disabled rain plan. The reading uses dark text on a pale background. The bilingual response repeats the same linked slide.
- The walking itinerary came from FreeShow's own OnStage builder using original text. Its short layout reproduced cues 1, 2 and 7 exactly. Changing the layout with Undo and Redo left the last live image intact.
- A loopback HTTP client updated the projected counter from 4 to 6 and changed played marks and a saved timer. Output lock refused six write requests with HTTP 423. Paused and running seeks, zoom and reset, clear and persistence passed.
- Simultaneous operators kept independent projects. A forced interruption after a save restarted with blank output. A deliberately truncated test session recovered its previous autosave into a separate project while preserving the damaged file.
- The full-screen test required a centered 16:9 image at six desktop sizes. The 800 × 450 window after leaving full screen and the reopened window matched their original image pixel for pixel. The display measurements are [left, top, right, bottom] coordinates with exclusive right and bottom edges.
- In a large layout, 1,000 navigation keys across 200 verified blocks took 335.45 seconds including imposed input delays and text recognition. The thread count stayed at 21. Resident memory started at 146.7 MiB, reached 155.8 MiB and ended at 151.5 MiB. This checks stability over a short rehearsal.

![Full screen and aspect ratios](fullscreen.jpg)

![Local controls and output](live-api.jpg)

## Linux first launch comparison

Four pairs ran in alternating order on a 1366 × 850 Xvfb display using fresh profiles, software graphics and an isolated network namespace. The upstream package is the official [FreeShow 1.6.8 amd64 .deb](https://github.com/ChurchApps/FreeShow/releases/tag/v1.6.8), checked against the release SHA-256 digest. The GPUI binary is the Linux optimized build at this tag. Each app kept its own normal window size. The timer stopped when X11 first reported a viewable FreeShow window of at least 800 × 500, polled about every 50 ms. Memory is the sum of proportional set size over the application process tree ten seconds later. This counts shared pages proportionally.

| Median of four fresh profiles | FreeShow GPUI | FreeShow 1.6.8 |
| --- | ---: | ---: |
| First large window visible | 642.5 ms | 5,741.0 ms |
| Process tree PSS after 10 s | 126.1 MiB | 493.9 MiB |

The original opens its first-run welcome dialog and starts additional services. GPUI opens a demonstration service with network control off. The original's networking attempts could not reach a network. The installed file payload totals 434,585,631 bytes for the unpacked FreeShow package and 48,314,712 bytes for the single Linux GPUI binary. Both use system libraries. The measurements exclude those libraries from disk size. The applications have different feature sets. This experiment does not establish equal-workload performance, ready-to-present latency or a speedup on Windows.

## Test files

The verification archive includes original PNG captures of the four shows, full-screen checks, controller changes and recovery tests. The Windows PNGs come from the release itself. The original Linux package SHA-256 was `74c24c999e1e85cc118a562250673d5d749277aaa76d6dae571eb3aff8e08ec2`. The 4-run data include each process count and whether all proportional sizes were readable. Total RSS across applications can double-count shared pages, so the table uses PSS.

For the automated release checks see [desktop-test.sh](https://github.com/McEazy2700/FreeShow-GPUI/blob/81a905b492979b33e33fe419769024a446376641/scripts/desktop-test.sh) and [the Windows workflow](https://github.com/McEazy2700/FreeShow-GPUI/blob/81a905b492979b33e33fe419769024a446376641/.github/workflows/windows.yml). The optional Linux probes in the archive require an isolated Xvfb desktop with the same test dependencies, the repository scripts on PYTHONPATH, an empty home and a temporary output directory. Never run them on your normal desktop. They send key presses and mouse clicks. The controller probe uses a disposable clipboard and ports 5505 and 5506. The recovery probe intentionally interrupts its test child and damages a temporary session to exercise the backup.

From the tagged repository root, use a separate isolated X11 session for each probe and set `FREESHOW_TEST_DISPLAY` to its display. The live API and recovery probes use the same 1366 × 850 desktop and xfwm4 window manager as the release tests. Call `python3 PROBE OUT target/release/freeshow-gpui` for either one. The projector probe additionally takes the full desktop resolution such as `1920x1200` as its last argument. For the launch probe point `FREESHOW_UPSTREAM` to the extracted Linux executable and `TESTDIR` to a new writable folder. Run `python3 pairs15.py 4` in an isolated network namespace with Chromium user namespaces supported. The install path is configurable in this copy of the probe.

## Remaining gaps

The reference for source compatibility is FreeShow 1.6.9-beta.1 at 9107f60. The name audit matched 90 of 168 upstream API actions to documented dispatch or query code. It does not test complete behavior. See the accompanying list of unmatched names. Remaining work includes RTMP and WebRTC, full multichannel mixing, cloud synchronization, complete editing and animation fidelity, remote clients, accessibility and translations. WebView-based embeds are excluded. No physical projector, capture card, camera, sound system, MIDI rig, licensed NDI runtime or real provider accounts were validated here.

[Additional coverage and known limits](https://github.com/McEazy2700/FreeShow-GPUI/blob/81a905b492979b33e33fe419769024a446376641/docs/TESTING.md)
