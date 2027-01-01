# WebRTC audience streaming

In Windows, open the audience window, then select **Live → RTMP / WebRTC → WebRTC**. Choose the audience output, frame rate and video bitrate. The current implementation manages one stream at a time. Close other capture of the same window. To include a microphone, start one locally, then select **Include live microphone**.

Paste the WHIP endpoint and, if required, a bearer token. Use an HTTPS service you trust. An HTTP connection to a local server exposes credentials and signaling to the network. The SDP offer includes an IP address of this computer. Choose **Review stream** and verify the server, output and audio. **Start stream** starts negotiation. Check live reception at the destination. **WebRTC LIVE • Stop** ends streaming. Stopping or losing the window or microphone also ends streaming. There is no automatic retry.

The sender uses native WebRTC with H.264 and optional stereo Opus. It requires a compatible WHIP ingest server with a reachable UDP candidate. No external STUN or TURN service is configured. NAT traversal, relay support, multi-destination operation and reconnection are limited. Review and test your network setup before use.

## Controller

The [local API](../api/README.md) accepts `start_webrtc_stream` and `stop_webrtc_stream` with the optional output `id` field. Select **Allow API start once** or **Allow API stop once** and keep this panel open. Approval expires in 30 seconds. The request cannot supply an endpoint, credentials, frame rate, bitrate or microphone. A request for a different protocol or output fails. The API response acknowledges the request. Use the operator and receiving service to confirm delivery.
