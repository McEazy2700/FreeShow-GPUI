# Receive an NDI® video source

NDI® is a registered trademark of Vizrt NDI AB. [Visit ndi.video](https://ndi.video/).

This experimental Windows x64 feature requires the official [NDI 6 Runtime](https://ndi.link/NDIRedistV6) installed under Program Files. Restart FreeShow after installation. The runtime and SDK are distributed separately by NDI. FreeShow uses the same installed runtime for [audience sharing](../../broadcast/README.md) and reception. The two controls are independent.

## Rehearse on a trusted network

1. On a second computer, start a test source with a moving counter or color bars. Keep private desktop content out of frame. Check the NDI Runtime settings on both computers, including any discovery server, before scanning.
2. On the presenting computer, unlock the controls and open **Camera → NDI® input… → Scan network**. Discovery can identify the receiving computer to other devices. The scan lasts about two seconds. No source opens automatically.
3. Choose **Review…** and verify the sender name and numeric address with its operator. Advertisements can be spoofed. FreeShow filters listings, while the NDI Runtime manages network traffic and source resolution. Use a trusted, isolated network.
4. Choose **Connect and preview**. The sender may see a receiver named FreeShow GPUI Preview. Check the video privately with the operator. The audience background should remain unchanged. Leaving this panel or locking the controls closes a private preview.
5. Select **Take live** while the preview is current. A new frame replaces the background under the text. Any active audience broadcast also includes this background. Avoid routing that broadcast back into the same show.
6. Use **Stop NDI** or the header Stop control to end reception. An on-air feed stays active when changing panels. Stop remains available while locked. There is no saved connection, automatic startup or remote action to open the receiver.

## Limits and troubleshooting

- Discovery excludes senders on the same computer. Only advertised numeric private or link-local IP addresses with a port are eligible. At most 64 choices appear after a scan. Review expires after one minute. Scan again to refresh the list.
- This is a single video input. Audio, metadata and PTZ are unused. The runtime must supply progressive BGRA or BGRX video up to 4096 × 2160. FreeShow scales to fit 1920 × 1080 and targets at most 30 frames per second. It keeps only the newest frame. The dropped counter includes local rate limiting and messages superseded before rendering.
- Take requires a preview frame less than 850 ms old. FreeShow drops queued preview frames at the switch. A change in dimensions or pixel format, a reported source change, a disconnect or a prolonged video stall ends reception. The last frame clears from the audience. Check the source and repeat the scan and preview to resume.
- If a scan fails immediately after stopping, allow the previous runtime operation to finish. Only one discovery or receive worker can run at a time.
- If sharing and receiving simultaneously, stopping the receiver leaves the separate audience broadcast enabled. Stop both before ending rehearsal.

## Verification

The offline tests use synthetic pixel buffers and simulated runtime calls. They cover ABI layout, endpoint filtering, stale and queued frames, invalid headers, padded rows, alpha, scaling, disconnection, queue overload, buffer release and a stalled worker. They perform no discovery or transmission. Interoperability with a live Windows sender and installed runtime still requires verification. During that check, disconnect the sender while live, verify the background clears, then restart the sender and verify reception requires a new operator action.
