# Live MP3 streams

Use **Audio → Streams** in the bottom drawer or **Streams** in Audio playlists. FreeShow can play one direct HTTPS MP3 feed on Main audio. Deck A and Deck B can continue independently. Use only a trusted feed that you have permission to play.

## Add and play

1. Select **Add stream…** and enter a name and the provider’s direct HTTPS audio address. Check the address before pasting it. **Add for this session** stores the entry in memory without making a network request. The address field is masked.
2. Stop any existing Main audio and stop the project timeline. Select **Audio outputs** to check the Audio destination. Return to Streams and start with a low volume.
3. Select **Review…** beside the desired name. Verify the HTTPS hostname, audio output and starting level. **Connect and play** sends one request. The provider can see this computer’s network address. Allow time for the first audio frames to arrive.
4. Use **Pause**, **Resume**, **Mute** or the volume controls in Streams or the Audio drawer. Pausing can leave playback behind the live feed. A long pause can close the connection. A live stream cannot seek or loop.
5. Select **Stream • Stop** in the header to disconnect, even with the output locked. Starting a different Main audio source replaces the stream. Removing an entry from the list does not stop an active connection. There is no automatic retry. Review again to reconnect.

The list holds up to 32 distinct names and addresses per session. Closing the app discards them. Shows, imported actions and playlists cannot supply stream addresses or initiate stream connections. Playback uses the system default or your pinned Audio output, with no fallback when a pinned device is unavailable.

## Optional local controller

Start the [local API](../../api/README.md), review the stream and select **Allow API start once**. Any authenticated local client can use this one permission during the next 30 seconds. Keep the Streams page visible and unlocked until playback starts. Leaving the page, restarting the API, changing the output or selecting **Revoke API start** cancels unused permission. Playback already in progress continues across pages.

Query the current permission.

```json
{"action":"get_audio_streams"}
```

The response’s `data` array is empty or contains one ready-to-send command. Send that object by authenticated WebSocket or REST POST. This example uses a placeholder ID.

```json
{"action":"start_audio_stream","id":"12345678123456781234567812345678"}
```

Only the exact current approval ID works. A command already queued before approval is rejected. Never send URLs, device selectors or credentials as command parameters. The API omits stream names, addresses, ICY metadata and output devices. The initial acknowledgement confirms that a connection was requested. Check the operator status for connection and playback errors. Use the ordinary audio commands on channel `main` for playback control.

```json
{"action":"stop_audio","channelId":"main"}
```

## Compatibility and privacy

- Use the final HTTPS URL with a DNS hostname, a trusted TLS certificate and a direct MPEG Layer III response. Literal IP addresses, URL credentials, redirects, web pages, playlists, HLS, AAC, Icecast broadcasting and encrypted media are unsupported. Paste only addresses you trust. DNS resolution depends on the local network.
- The player strips initial ID3 tags and interleaved ICY metadata. It accepts mono or stereo MP3 at a stable sample rate. Changing bitrate is supported. Windows uses a WinRT media stream source. Linux needs the GStreamer base and good plugins, including the MP3 parser and mpg123 decoder.
- The app sends one HTTPS GET without sign-in cookies or credential lookup. Media engines receive bounded audio frames. The app does not save the stream to disk. The operating system, network and provider may retain connection records. Stream content is not part of the microphone WAV or audience MP4 audio input.
- Connection and read waits time out after 15 seconds. A session is limited to 12 hours or 2 GiB. Repeated connection errors may indicate an unsupported audio format or a provider that requires redirects, cookies or authorization.
- Automated checks use generated MP3 silence, an isolated loopback HTTP response, a muted Linux test sink and a Windows media source without an output device. Rehearse playback on the intended system and output before relying on it.
