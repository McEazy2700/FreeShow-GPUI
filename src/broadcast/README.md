# Share the audience output over NDI® on Windows

NDI® is a registered trademark of Vizrt NDI AB. [Visit ndi.video](https://ndi.video/) for information and [tools](https://ndi.video/tools/).

## Requirements

Use Windows x64 with Windows Graphics Capture, a Direct3D 11 adapter and Windows 10 version 2004 or newer. Install the official [NDI 6 Runtime](https://ndi.link/NDIRedistV6) under Program Files, then restart FreeShow. This repository does not include a runtime, installer, SDK headers or NDI tools.

Sharing uses the **primary audience window**. Receivers get the opaque client area, including any camera or screen shared in that output. The sender excludes the desktop behind it, overlaid applications, cursor, native window frame and stage display. It sends no audio or separate alpha channel.

## Before the show

1. Put the computer on a trusted network and open the primary audience output. Use its final size and verify its content before sharing. Fullscreen works best.
2. Open **Settings → NDI® video output**. Enter a source name, optional comma-separated discovery groups, and a target of 15, 25 or 30 fps.
3. Select **Review sharing** and verify the name, groups and content. A source can identify this computer. Anyone who can reach the source could view or record current and future content. Discovery groups provide no access control.
4. Choose **Share audience video now**. Check dimensions, receiver count, frames sent and missed intervals. The header keeps a Stop control visible when you leave this page.
5. Select **Stop sharing** before changing the window or ending the show. Closing, replacing, minimizing or resizing the audience window ends the session. A reopened output needs new confirmation.

## Troubleshooting

- If the runtime is missing, verify the official installation and restart the app. The loader searches the NDI installation tree under the Windows Program Files known folder. It accepts the NDI runtime directory variables only inside that tree. It ignores the working directory and PATH.
- If the audience frame cannot be identified, switch to fullscreen, avoid resizing during startup, and try again. The maximum client size is 4096 × 2160. The sender omits one trailing column for an odd width.
- If no receivers connect, check the receiver’s network and discovery groups. The sender reduces its rate when nobody is connected. Missed intervals count worker scheduling overruns, not network packet loss. Reduce the output size or frame rate if necessary.

## Verification

The automated suite exercises ABI offsets, synthetic frame bounds and stride padding, configuration validation, cancellation, and single-use confirmation. These tests never load the runtime or transmit frames. A physical Windows receiver test is still required to verify interoperability with the installed runtime, including discovery, capture clipping and color fidelity.

Technical references include the official [dynamic loading](https://docs.ndi.video/all/developing-with-ndi/sdk/dynamic-loading-of-ndi-libraries), [sender](https://docs.ndi.video/all/developing-with-ndi/sdk/ndi-send) and [frame type](https://docs.ndi.video/all/developing-with-ndi/sdk/frame-types) documentation.

## Record an audience window on Windows

Open the audience output at its final size. In **Settings → Record audience video**, choose one visible audience window, select 15, 25 or 30 fps, then choose a new local MP4 filename. Review the output and destination. Select **Start recording** only once you have permission to record the people, content and screens being presented.

**REC • Stop** remains in the top bar. You can return to Show while recording. Minimizing, resizing, closing or replacing the chosen output ends the recording. Stop the recording and wait for the saved path before closing the application. Keep the destination attached and allow enough free disk space. A crash or system shutdown can leave an unfinalized file.

- The operator uses Windows Graphics Capture and Media Foundation. The MP4 has one H.264 video track and no audio. It excludes stage outputs and operator controls. Use the separate Microphone controls for a WAV file.
- Keep the window between 64 × 64 and 4096 × 2160. Odd dimensions lose the last column or row. Available encoder resolutions and frame rates depend on the system. Check the missed interval count during rehearsal.
- A window can have one active capture. Stop NDI sharing on the same window before recording. The recorder runs for up to 12 hours. A long recording writes to a temporary folder beside the destination and publishes only after the encoder has finished.
