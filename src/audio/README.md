# Audio playlists

Open **Audio → Playlists**. Use **Import** to add local audio files to the project. Search by filename or cue name. **+ Add** appends a file, and **Add matches** appends all matching project files in library order.

- Use **New** to create a playlist. Use the arrows beside its name to switch lists. Edit its name, volume or crossfade time and press **Save**.
- Choose **Deck A** or **Deck B** before starting a playlist. The decks advance independently. A slide soundtrack or a file started directly in the Audio drawer has its own player. **Stop** in a deck stops just that deck. **Stop** in the Audio drawer clears all three players.
- **Cue** edits a single occurrence of a file. Enter In, Out and fade times in seconds. Blank Out means the file's end. Each occurrence can have its own label, trim points, level and fades. Use **Copy** for another occurrence. Changing cue points or playlist order takes effect on the next start.
- **Auto next** advances at the end of a cue. **Loop** wraps at the end of the list. **Shuffle** builds a new order at the next start and plays each entry once before reshuffling. Clicking **Play** beside a cue starts from that entry.
- Crossfade and cue fades accept 0–60 seconds. Crossfades use two voices per deck. **Fade** fades the deck to silence over its configured crossfade duration, with a one-second minimum. The deck's live volume buttons change playback gain. Use **Save** to store the playlist's default level.

Playlists are local to this installation and are stored in `audioPlaylists.json` under the application data directory. They reference local files by path. A missing file is skipped when another playable item is available. Moving the original files can break these references.

The player follows native media positions. Cue and fade accuracy depends on codec seek behavior and the operator event loop. It does not provide sample-accurate editing or individual hardware output routing.

The `audio::` tests use simulated media positions and a deterministic clock. They do not play audio. Rehearse the transitions on the intended output system before a live event.

## Processing a local track

1. Open **Audio → Playlists**, choose **Cue**, save any new trim points, then open **Cue → Effects** on that occurrence.
2. Set input gain and the six equalizer bands in dB. The 60 Hz and 12 kHz bands are shelves. The four bells at 170 Hz, 500 Hz, 1.5 kHz and 4.5 kHz have Q = 1. For low sample rates, leave bands at or above half the sample rate at 0 dB.
3. Optionally enable the **Compressor**. Adjust its threshold, knee, ratio, attack and release. The **Peak limiter** catches sample peaks with an instant attack and adjustable release. Both dynamics stages link the two stereo channels. The ceiling applies to individual samples and does not guarantee a true-peak limit between samples.
4. Choose **Render copy**. This runs locally in the background, without playing sound. Review duration, peak levels and maximum gain reduction. If samples clipped, lower gain or enable the limiter and render again. **Reset controls** restores the draft defaults.
5. Choose **Apply to cue** to save this version. **Bypass effects** switches back to the original and **Use processed** restores the saved copy. These changes take effect on the next playlist start. They preserve the deck's output route, cue points, fades and level. Locking output blocks rendering, applying and bypassing.

Each render reads the entire original file. Repeated occurrences can have different settings. A playing deck keeps its current version until restarted. This is offline processing for playlist cues. It does not process live inputs, slide soundtracks or the final mix. Selecting another cue, saving cue points or closing the effects editor discards an unapplied render.

The native decoder accepts supported mono and stereo WAV, FLAC, MP3, AAC, M4A and Ogg Vorbis sources at 8–192 kHz. Local input files must be regular files up to 192 MiB. Each copy is a 16-bit PCM WAV at the original sample rate, limited to one hour or 256 MiB, whichever comes first.

Back up the current profile's `audioPlaylists.json`, `audio-renders/` and original tracks together. The playlist stores effect settings and references, without embedding audio. The render folder has a 2 GiB and 4096-entry limit. Applied versions remain on disk because other cues or active decks may still use them. If space runs low, close the app and back up the folder before removing any unreferenced copies. The original tracks are never overwritten.

The effects tests process generated sample data in temporary directories. They check transfer levels for each frequency band, sample clipping, stereo linking, cancellation and playlist persistence without starting a physical audio output.

### Desktop regression

The [effects screenshot](../../docs/audio-effects.png) shows the review step with a generated calibration signal and idle decks. In an isolated 1920×1280 Xvfb session with xfwm4, run `FREESHOW_TEST_DISPLAY=$DISPLAY /usr/bin/python3 scripts/audio_effects.py OUTPUT_DIR target/debug/freeshow-gpui`. The script uses a private profile, clicks the native controls and verifies both the stored settings and the resulting PCM peaks. See [the test script](../../scripts/audio_effects.py) for the fixture.

## Browse and exchange playlists

Choose **Audio → Playlists → Browse** to see the saved playlists alphabetically, with track counts. **Open** selects a list for editing without starting playback. Save any pending cue or playlist edits before switching. A playing deck keeps the version it started with.

- **Import playlist** opens a UTF-8 `.m3u` or `.m3u8` file or FreeShow's `Config/settings_synced.json`. FreeShow imports read the `audioPlaylists` collection only. Use the arrows to choose a playlist. Its name, order, shuffle, loop, auto-next, crossfade and volume are preserved. Ineligible playlists are counted and excluded.
- Review the displayed local paths before choosing **Import as new**. Relative paths resolve against the selected file's directory. The app checks each referenced file for a supported local audio header, then saves a new playlist under a fresh identifier. A missing file prevents that playlist from being saved. Closing the browser cancels the pending import. Importing neither copies the tracks nor changes a playing deck.
- **Export M3U8** writes the selected saved playlist's name, ordered original paths and cue labels into a new UTF-8 file. Repeated entries remain separate. Tracks under the export folder use relative paths. **Other tracks use absolute paths, which can reveal usernames and folder names.** Review before sharing. M3U files omit trims, fades, processing, volume and playback options. No sound files are embedded. Choose a fresh destination name because existing files are never replaced.

The import limit is 8 MiB, 256 playlists and 4096 tracks total per file. M3U supports `#PLAYLIST` and `#EXTINF` names. Duration hints do not change cue times. Streaming playlists, URLs, UNC paths, Windows mapped network drives, special devices, symbolic links, Windows reparse points and nested playlist references are rejected. Use trusted files on a local disk. A mounted remote filesystem on Unix can appear to be an ordinary directory.

## Local API playback

To let an authenticated controller start specific audio files or playlists, enable the local API and open **Review playback**. See [approved playback](../api/playback/README.md) for the session controls, deck routing and example requests.

For reviewed, session-only HTTPS MP3 input on Main audio, see [Live MP3 streams](streams/README.md).
