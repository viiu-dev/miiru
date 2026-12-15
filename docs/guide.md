# Miiru guide

[Quick start](../README.md#quick-start) · [Playback](#playback) ·
[Shortcuts](#shortcuts) · [Anki](#connect-anki) · [Study](#study) ·
[Shinchoku](#shinchoku) · [Linux](#linux-desktop) · [Configuration](#configuration)

## Playback

Open Miiru in the browser where you use [Yomitan](https://yomitan.wiki/).
Choose **Local file** to pick a video, or **Open link or path** to enter a
path on the server, a YouTube link, a magnet link or a `.torrent` URL.
YouTube playback uses `yt-dlp`. Use media and sources you have permission
to access. External search indexers are opt-in under **Settings → Trackers
& FlareSolverr**.

1. Open **Player tools → Subtitles → Local file**. Choose a Japanese `.srt`,
   `.vtt`, `.ass` or `.ssa` file as the primary track. Add a translation as the
   secondary track if you want to peek at it.
2. Open **Transcript** and select a line to jump to it. If the timing is off,
   use the sync action on a line or adjust **Timing** in Player tools.
3. In **Settings → Player**, choose whether to pause on hover or at the end
   of each line. **Settings → Subtitles** controls text appearance and Jimaku
   subtitle lookup.

**Continue watching** lists recent titles for 14 days. Reopening an older
title still restores your position. For offline playback, choose **Download**
and check the destination and included tracks. The default destination is
`~/Documents/miiru/` on the server. **Downloaded episodes** reopens saved copies.

## Shortcuts

These are the defaults. Change them in **Settings → Keybinds**.

| Keys | Action |
| --- | --- |
| `A` / `D` | Jump to the previous or next subtitle |
| `L` / `R` | Loop the current line or replay the previous one |
| Hold `T` / `Shift+T` | Peek at the translation or pin it |
| `C` / `Shift+B` | Toggle subtitles or blur them for listening practice |
| `Q` | Toggle automatic pause at the end of each line |
| `B` | Bookmark the current line |
| `U` | Update the latest Anki note |
| `P` / `N` | Switch to the previous or next episode |
| `F` | Toggle fullscreen |

## Connect Anki

**Yomitan creates the note. Miiru adds the scene.** First confirm that you can
send a word from Yomitan to [Anki Desktop](https://apps.ankiweb.net/) using
[AnkiConnect](https://ankiweb.net/shared/info/2055492159).

1. Leave Anki open. In **Settings → Anki Mining**, select **Load decks & fields**.
   The default AnkiConnect URL is `http://127.0.0.1:8765`, as seen from the Miiru server.
2. Choose the same **Target Deck** and **Note Type** as in Yomitan. Map
   **Sentence**, **Sentence audio**, **Screenshot** and **Source** to the
   corresponding fields. Leave Yomitan's definition field unmapped.
3. Check the overwrite switches. Turn off overwrite for any field that
   Miiru should fill only when empty. Select **Save Mining Settings**.
4. Play a video with Japanese subtitles and add a word using Yomitan.
   Automatic updates are on by default. Check the resulting note in Anki:
   **Source** should link back to the scene.

For a manual capture, press `U` during the line or use **Update last Anki
card from this cue** in the transcript. This updates the newest note in the
target deck, which must match your selected note type. To set the **Word**
field yourself, select text in the subtitle before capture.

Add reference decks such as Kaishi for vocabulary analysis. Episode statistics
can suggest lines with one unfamiliar word. Matching is by exact headword,
so inflected forms can appear unfamiliar.

## Study

Choose **Full Immersion + Study** during setup to show the Study and
Statistics tabs. **Study** offers grammar, kana and conjugation practice.
The player's **Grammar** sidebar finds patterns in the current subtitle track.

For kana, choose **Characters** to narrow the sounds, then type romaji.
`Space` reveals the answer and `Enter` checks it. Resetting a session keeps
your lifetime accuracy and response times.

## Shinchoku

[Shinchoku](https://github.com/tensake/shinchoku) is optional. Enter your
server URL and account details under **Settings → Shinchoku**, then use
**Test Connection** and **Save Shinchoku Settings**. Use HTTPS for remote servers.

- **Playback and mining telemetry** records sessions and mined terms,
  including example sentences and source links. Enable the separate watch-time
  metric only if another integration isn't already counting those hours.
- **Cross-device sync** lets you choose library and playback, mined words and
  bookmarks, or study progress independently.
- **Watch together** hosts a shared session from the player. Set your display
  name in **Settings → Watch together**. You can protect a room with a PIN.
- **Statistics** shows activity and mined words. Forecasts need at least
  14 days of pace history. Use **Sync Anki retention** with Anki open.

To encrypt new uploads, enable **Encrypt new logs** in Shinchoku under
**Settings → Data** and enter the same password in Miiru. Existing logs
keep their original format. Server-side reports and search use readable entries.

## Linux desktop

After installing the [build prerequisites](../README.md#quick-start) and the
WebAssembly target, run `./scripts/install.sh` from the project root.
It builds the server, browser client and tray launcher, then installs them
for your user. Start **Miiru** from the desktop menu or run `~/.local/bin/miiru`.
Pass `--no-browser` to start in the tray. Launching again opens the running instance.

Run the installer again to update. `./scripts/uninstall.sh` removes the app
and desktop integration while keeping your database and settings.

## Configuration

Miiru listens on `127.0.0.1`. The [Axum server](../crates/miiru-server)
builds the [Leptos client](../crates/miiru-client) and generates its WebAssembly
bindings automatically. The [shared crate](../crates/miiru-shared) contains
the subtitle parser and data types. The [desktop launcher](../crates/miiru-launcher)
manages the server and tray icon.

| Variable | Purpose |
| --- | --- |
| `MIIRU_PORT` | HTTP port, default `3000` |
| `MIIRU_DB_PATH` | SQLite database, normally `$XDG_DATA_HOME/miiru/miiru.db` |
| `MIIRU_DATA_DIR` | Runtime storage for caches, downloads and helper tools |
| `MIIRU_ASSETS_DIR` | Override the frontend assets directory |
| `MIIRU_TRACKERS_FILE` | Local JSON array of tracker configurations |
| `MIIRU_ANNOUNCE_TRACKERS` | Comma-separated announce URLs for generated magnets |

`XDG_DATA_HOME` defaults to `~/.local/share`. A checkout with an existing
`./miiru.db` uses that database unless overridden. Keep **Settings → Backup
& Restore** exports private because they can contain credentials.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| The WebAssembly build fails | Run `rustup target add wasm32-unknown-unknown` for the active toolchain. |
| Video opens but doesn't play | Check browser codec support. Try a WebM file with VP9 or an MP4 with H.264. |
| No embedded MKV subtitles | Check `ffprobe -version` and `ffmpeg -version` on the server, or load a separate text track. |
| Yomitan can't scan a line | Allow the extension on the local Miiru URL and use a text track. Subtitles baked into the video aren't selectable. |
| Anki fields stay empty | Check the deck, note type, field mappings and overwrite switches. For media captures, check that FFmpeg is on the server's `PATH`. |
