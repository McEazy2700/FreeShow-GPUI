# Slides with local video

1. Choose **Item** on a video in **Media**. This adds a centered video box to the selected slide. **Background** replaces the slide background instead.
2. On **Edit**, move or resize the box and select its fit. **Clip** removes the chosen edges. **Zoom** expands the remainder to the box. Choose **Loop** or **Play once**. These edits change slide metadata and leave the video file alone.
3. Take the slide during rehearsal. Thumbnails show a static **Video** label and the video areas on the live slide remain empty until enabled.
4. Open **Player** with Ctrl+9 and choose **Review slide videos**. Check every full path and loop setting. Only approve trusted files. **Enable and play** starts them immediately, muted, on the live slide.
5. Use **Pause items**, **Resume items** and **Restart items** to control all the slide videos together. Output lock freezes the picture. F1 hides all slide media including the background. Restoring media starts the approved clips again. **Stop items** and **Clear all** remove all slide video permissions.

## Playback behavior

- The app remembers up to 16 approved sources in memory during this session. Later takes may reuse them, including other shows referencing the same files. No permissions are saved to the project. A new video or changed loop or filter setting requires review of that slide before its videos play. File length and modification time are rechecked whenever a decoder opens. These checks cannot guarantee a file's contents, so use files under your control.
- Each live slide can use up to two distinct video paths. Copies of a file share playback and must have matching loop and filter settings. Each copy can have its own position, fit, opacity and crop. A continuous source keeps its playhead across adjacent slides. A departing slide uses the last visible video frame during the transition. Background and standalone Player transports operate separately.
- Audience displays follow the media layer mask. A native stage layout can show the live composition using its output view. Static thumbnails and remote text feeds do not stream video.
- The app recognizes FreeShow media file items with absolute paths to MP4, M4V, MOV, WebM, MKV, AVI and WMV videos. Actual codecs depend on the system media backend. URLs, UNC shares, relative paths, symbolic links and Windows mapped network drives are refused. Use a local folder. No audio from slide video boxes is routed to the program.
- Trim points, variable speeds, flips and nonstandard blend modes require a pre-edited clip. Unsupported settings and invalid crops can prevent approval. Repair the slide in Edit or replace the item with a compatible local clip.

## Desktop regression

Run `src/video_item/desktop.py OUTPUT_DIR PATH_TO_BINARY` using the isolated Xvfb environment in `scripts/desktop-test.sh`. The test creates a disposable project with two copies of the synthetic motion fixture. It checks approval, shared frame timing, precise clipping, movement, lock, media visibility, navigation and permission revocation from the pixels of a native audience window.
