# FreeShow GPUI

A native Rust / GPUI port of [ChurchApps FreeShow](https://github.com/ChurchApps/FreeShow). This is an experimental, incomplete preview. Keep your original FreeShow library backed up. Rehearse with your own shows before using it live.

[Download Windows x64 previews](https://github.com/McEazy2700/FreeShow-GPUI/releases) · [Windows builds](https://github.com/McEazy2700/FreeShow-GPUI/actions/workflows/windows.yml)

![Operator view](docs/operator.png)

## Try it

Download the unsigned `FreeShow-GPUI.exe` from Releases. Use Windows 10 or 11 x64 with a Direct3D-capable graphics driver. Check the adjacent SHA-256 file with `Get-FileHash .\FreeShow-GPUI.exe`. The application needs no Electron installation.

1. Start with the example service or use **File → Import shows**. Choose FreeShow `.show` files, images, or a UTF-8 text file with blank lines between slides. Dragging files onto the main window also imports them.
2. Select a show on the left. Click a slide to send it to the preview. **Ctrl+O** opens the audience window. Settings lets you choose a monitor. Double-click the output or press F11 there for full screen. Stage opens a separate speaker view with notes, current and next slides and a clock.
3. Shift-click a slide to edit. Click **Apply changes** or press Ctrl+S in Edit before leaving. The output holds its current frame until you send the slide again. Edits to repeated slides affect all linked instances. Global group buttons add slides. Layout lets you repeat, move or remove groups.
4. Use **File → Export show** to save a separate `.show` copy. Save the whole service as a native `.fsproject` document with Ctrl+S in Show mode. Applied changes autosave locally under `%LOCALAPPDATA%\FreeShow-GPUI\session.json` on Windows. Project files reference local media by path.
5. The drawer includes image backgrounds, local audio, message overlays, background presets, OpenSong/Zefania XML scripture import, an event date and notes, and countdown timers. Use only media and texts you have permission to present.

| Shortcut | Action |
| --- | --- |
| Left, Right, Space | Previous or next slide |
| Home, End | First or last slide |
| L, B | Lock output, hide or restore slide text |
| F1 | Clear all |
| Ctrl+N, Ctrl+I | Create or import shows |
| Ctrl+Z, Ctrl+Y | Undo or redo applied project changes |
| Ctrl+O, F11 | Toggle audience output or full screen |

## Compatibility

The reader uses the FreeShow `[id, show]` format, active layouts, repeat references, child slides, disabled states, speaker notes, simple inline text attributes and local image backgrounds. The source JSON is retained for export. Editing a text box replaces its runs with a single style. The editor edits the first text item. The renderer combines text items into a fitted 16:9 frame. Original CSS positioning, advanced templates, dynamic objects, transitions, video, camera sources, timeline automation, MIDI, NDI, remote/network services, cloud sync, external providers and complete project/library migration are outside this preview. Stage, drawing, scheduling, scripture, media and group tools provide a subset of FreeShow's controls. The built-in night preset belongs to this port.

## Build

Use stable Rust and Cargo. Windows builds use the MSVC x64 toolchain and Windows SDK (including fxc.exe). On Linux install the GPUI build dependencies, including a C/C++ toolchain, libxcb, xkbcommon and xkbcommon-x11 development libraries and a Vulkan driver. Linux audio uses ffplay. Windows audio uses WinMM with installed codecs.

```sh
cargo test --locked
cargo build --locked --release
cargo run --locked --release
```

GitHub Actions runs a Windows build, tests and executable smoke check. Passing builds produce an artifact. A version tag starting with v publishes a preview release with the standalone executable and checksum.

## Credits and license

GPL-3.0-only. Based on [FreeShow 1.6.9-beta.1](https://github.com/ChurchApps/FreeShow/tree/9107f605f925970dae4e52cb71cf4c1b4ffb4765) by ChurchApps and contributors. This independent rewrite uses FreeShow's icon, theme, data conventions and SVG paths from its frontend icon set. Material icons by Google are provided under Apache 2.0. See LICENSE and docs/Apache-2.0.txt. The example service and night background are original.
