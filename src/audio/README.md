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
