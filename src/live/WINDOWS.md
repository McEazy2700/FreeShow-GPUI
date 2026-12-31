# Present one application window on Windows

Use **Camera** or **Live → Sources and preview**. This feature requires Windows 10 version 2004 or newer, Windows Graphics Capture and a Direct3D 11 graphics adapter. It captures video only. FreeShow stores no window choices in the project.

1. Open a dedicated application window with public content. Set its final size before scanning. The video can include the title bar, controls and anything the application draws inside that window. Remove private content first.
2. Unlock the presentation and choose **Scan windows**. Only this action lists application window titles. The scan collects names, process IDs and window properties without recording frames.
3. Choose **Review…** on the desired row. Check the title, client dimensions and process ID. Confirm **Preview this window**. This starts a private, video-only capture. Verify the actual image, especially when several windows have similar titles.
4. Choose **Take live** when ready. The preview queue is cleared and FreeShow waits for a new frame from the same Windows capture item. This replaces the background behind your slides and appears in any active audience broadcasts.
5. Use **Stop window capture** or the header **Stop** control to end the feed. Leaving the panel or locking before Take cancels a private selection or preview. A live feed continues across pages until stopped, replaced or lost. You can always stop it while locked.

## Boundaries

- Windows captures the selected window directly. FreeShow never switches to the foreground window or falls back to copying the desktop. Other applications covering the selected window should stay out of the image. Cursor and secondary-window capture are disabled. New text, notifications or content drawn inside the selected window can appear live.
- Windows belonging to FreeShow, owned dialogs, hidden or minimized windows, system surfaces and untitled windows are excluded. Up to 128 eligible windows appear per scan. Scan again if the selection is older than 90 seconds.
- Changing the window title, resizing, minimizing, hiding, closing or losing access to the window ends the feed. A replacement with the same title never takes over an active session. Some applications constantly update their window titles or block capture. These inputs may stop or appear blank.
- Use a window up to 4096 × 2160 pixels including its frame. FreeShow scales down proportionally to fit 1920 × 1080 and samples at approximately 30 fps. A static image can remain visible while the source still passes its checks. If Windows supplies no new frame when starting or taking live, FreeShow times out after six seconds.
- Windows capture policy and protected-content restrictions still apply. No source reopens automatically after a loss. Review the new source before taking it live again.

## Rehearsal

Automated tests exercise synthetic images and window state, including odd dimensions, transparent borders, stale frames, invalid identities, minimized and protected states, stalled workers and source loss. They do not open real windows for capture.

Before an event, test the actual Windows build with a dedicated, non-sensitive test window. Cover it with a second test window, move it, let its contents stand still, then verify a fresh Take. Verify Stop from another page. Repeat with minimize, close, resize and a title change, checking that the background clears and no other window replaces the source.
