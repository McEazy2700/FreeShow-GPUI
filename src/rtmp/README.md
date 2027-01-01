# Audience streaming on Windows

Open the audience window and set its size first. In **Live → RTMP / WebRTC → RTMP**, choose the audience output, frame rate and video bitrate. A stage window is never eligible. Stop other capture or recording of the same window first. To add voice, start an available microphone locally and select **Include live microphone**. The app does not automatically select system audio, embedded media or a backup device.

Use an RTMPS application URL such as `rtmps://stream.example.org/live` and paste the stream key in the separate masked field. The server must accept RTMP v3, AMF0 and the standard publish flow. Plain RTMP only works with a numeric private or loopback IP address. It exposes the stream key and media to anyone monitoring that connection. Use accounts and destinations you control.

Select **Review stream**, check the host, format, output and microphone, then **Start stream**. The initial connection may take a few seconds. Watch for a live frame count and verify reception with the destination. All future slides, cameras and shared screens on that output will be sent until stopped. Changing pages or locking the desk keeps an active stream live. Use **RTMP LIVE • Stop** in the header to stop. The operator must review again after a disconnect. Credentials are excluded from saved projects.

The native Windows encoder uses Media Foundation H.264 with timestamped video frames. Optional stereo AAC uses the live microphone tap at 44.1 or 48 kHz. Muting and pausing the input send silence. Input or window loss, a size change or excessive network backlog ends the stream. The current panel manages one output and destination at a time. Multiple destinations, failover and service-specific sign-in flows are outside this implementation.

## Controller

Enable the [local API](../api/README.md), review the stream locally, and select **Allow API start once**. Keep the panel open and unlocked. For 30 seconds, an authenticated loopback controller may send `{"action":"start_rtmp_stream","id":"audience"}`. Omit `id` to target the reviewed output. **Allow API stop once** similarly authorizes `stop_rtmp_stream` for the active output. Controller requests cannot select a URL, key, microphone, encoder, path or bitrate. The response acknowledges a request. Check publication on the desk and at the receiver.
