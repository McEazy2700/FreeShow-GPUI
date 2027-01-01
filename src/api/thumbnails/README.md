# Shared thumbnails

## Approve a snapshot

1. Start the local server under **Settings → FreeShow API**. Choose **Review thumbnail** and use the native file picker to select a local picture, video or PDF. Preparation runs in the background. The video decoder starts muted and stops after capturing a poster frame.
2. Check the file name and picture. Use **Next page** and **Previous page** to inspect a PDF. **Share all pages** authorizes the whole document's previews. For individual pictures or videos, choose **Share thumbnail** or **Share poster**.
3. Choose **Revoke thumbnail**, **Revoke all thumbnails** or **Stop API** to end access. A client can retain previews it already downloaded.

Every authenticated client in this API session can read the approved file's base name and the rendered previews. The API sends no original files, audio, directory paths, PDF text layers or EXIF data. Playback and thumbnail permissions are separate. A changed or deleted file leaves its approved snapshot intact. To replace a preview, revoke it and review the file again.

The app prepares images, video frames and PDF pages only during local review. Client requests operate on that in-memory snapshot. Locking the operator or opening Edit blocks thumbnail requests. Restarting the API clears all permissions.

## Controller requests

Use an authenticated WebSocket or REST POST. The two image-returning actions reject REST GET so file selectors stay out of URLs.

```json
{"action":"get_thumbnail_items"}
```

The response's `data` array lists approved snapshots with opaque session `id`, `name`, `type` (`image`, `video` or `pdf`) and `pageCount`. Use the returned ID in place of `snapshot-id` below.

```json
{"action":"get_thumbnail","id":"snapshot-id"}
```

The response's `data` is a base64 image data URL. Pictures use PNG. A video poster or the first page of a PDF uses JPEG.

```json
{"action":"get_pdf_thumbnails","path":"snapshot-id","data":{"width":240,"offset":0,"limit":4}}
```

The response's `data.pages` contains JPEG data URLs in document order. Omit `data` for full-size previews beginning on the first page. Read `data.pageCount` for the total. When `data.nextOffset` is a number, use it as the next request's `data.offset` until it becomes null. Offsets start at zero. Limits range from 1 to 64 pages. A reply may contain fewer pages to fit the transport and processing budgets.

- Supply exactly one of `id` and `path`. For FreeShow compatibility, `path` accepts the opaque ID or an exact, already known approved absolute path. This field only matches a session entry. Response `path` fields always contain the opaque ID.
- Both image requests accept optional `data.width` and `data.height` between 1 and 480 pixels. Previews preserve aspect ratio and fit these bounds without enlargement. Resized replies return up to eight pages. Wait at least 100 ms between requests with dimensions.
- One image request runs at a time. A request has the API's 1.2-second deadline. The URL payload is capped at 480 KiB within the 512 KiB message budget. Stale, busy, malformed and unapproved requests return a generic error.

## Local review limits

The session holds up to 16 snapshots and 16 MiB of encoded previews. Each document may use up to 8 MiB and each encoded picture up to 352 KiB. Preparation checks a 20-second deadline between decode operations. A current decoder call can finish after cancellation, and its result is discarded.

- PNG, JPEG, GIF and WebP accept up to 48 MiB and 24 megapixels. Only a still frame is shared, up to 288 pixels on the longer side.
- Supported local video containers accept up to 2 GiB. The native decoder has six seconds to deliver a frame. Video posters and PDF pages fit within 480 × 480 pixels.
- PDFs accept up to 24 MiB and 64 pages. The native PDF importer's page geometry, stream expansion and embedded image checks also apply. A decoding failure cancels the review without sharing partial results.
- Remote addresses, UNC paths, symlinks, Windows reparse points and mapped network drives on Windows are unsupported.
