# Microphone to Icecast

Start the microphone locally, unmute it and leave it running. Open **Icecast** and enter the URL of an Icecast mount and the source password. Choose **Review stream**. Check the exact host and mount before selecting **Start stream**. Use **Icecast • Stop** from any page, including while locked. Muting or pausing sends silence. Stopping or losing the input disconnects the stream. Closing the app ends it as well.

Use a trusted HTTPS endpoint. Plain HTTP works only with explicit loopback or private IP addresses. On HTTP both password and audio are exposed to network observers. Use the source username `source`. Passwords and URLs are session inputs, excluded from saved projects. The server controls listener access. The private listing flag alone does not restrict access.

Audio comes from the active 44.1 or 48 kHz input after gain and mute. A bounded tap supplies a separate encoder, independent of WAV and audience MP4 recording. The source uses HTTP PUT with an Ogg Opus stereo stream at 48 kHz and a target bitrate of 96 kb/s. The client waits for HTTP 100 or 200, never follows redirects and does not reconnect automatically. Review again after a disconnect. The other audio decks and currently playing song metadata are excluded. There is a 12-hour session limit.

With the [local API](../api/README.md) enabled, **Allow API start once** or **Allow API stop once** authorizes a single `{"action":"toggle_icecast"}` via POST or authenticated WebSocket within 30 seconds. An optional boolean `value` must agree with the approved direction. Keep the Icecast panel open and the desk unlocked. Revoke permission to cancel. Acknowledgement confirms a requested operation. Check live status locally.

The executable includes libopus. See [its license](COPYING) or run the app with `--opus-license`.
