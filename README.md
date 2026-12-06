# Miiru (観る)

A local-first **language-learning media player and Japanese vocabulary mining tool** built with **Rust** (Axum + `librqbit` + SQLite) on the backend and **Leptos (WebAssembly)** in the browser.

Miiru is designed as a neutral study tool for playing user-owned media files and user-configured sources alongside selectable DOM subtitles compatible with browser dictionaries such as **Yomitan**, plus automated **Anki** flashcard enrichment. Because Yomitan runs inside your web browser, Miiru serves a fast local web application on `http://127.0.0.1:3000` with selectable subtitle overlays (including inside fullscreen mode), ephemeral HTTP Range streaming with optional local offline caching, and server-side playback tracking.

---

## Disclaimer

Miiru is a general-purpose language-learning media player. **No media files, torrent trackers, indexers, or copyrighted content are bundled, hosted, provided, or endorsed by this project.** Out of the box, only direct local/magnet link input is enabled; any external RSS, Torznab, or HTML indexers must be explicitly configured by the user in Settings or via a local gitignored configuration file. You are solely responsible for ensuring you have the legal right to access and stream any media or sources you configure.

---

## Architecture

Miiru is structured as a four-crate Cargo workspace so the client, server, launcher, and future mining/auth extensions stay cleanly separated:

```text
crates/
├── miiru-shared/   # Shared domain types, 13 aikyatchi theme keys, SRT/VTT/ASS subtitle parser
├── miiru-client/   # Leptos 0.8 + aikyatchi WebAssembly SPA (Search, Library, Player + Yomitan DOM overlay, Statistics, Study, Settings)
├── miiru-server/   # Axum HTTP API, librqbit ephemeral HTTP Range streaming, user-configured indexers, FlareSolverr, Jimaku.cc, SQLite
└── miiru-launcher/ # Lightweight native Rust desktop launcher (StatusNotifierItem tray, freedesktop notifications, single-instance)
```

### Key Design Decisions
- **On-demand streaming**: When streaming user-provided magnet/torrent sources via `librqbit` (`only_files: Some(Vec::new())`) with a custom `EphemeralStreamStorage` backend, only pieces in the active player's lookahead window (or sought range) are fetched into a bounded RAM cache with temporary spill storage. Explicit local episode downloads use a separate library directory and remain available offline.
- **Browser + Yomitan First**: Subtitles (`.srt`, `.vtt`, `.ass`/`.ssa`) are parsed into clean selectable DOM text (`<div class="miiru-subtitle-overlay">`) inside the fullscreen player container so Yomitan can scan Japanese text in both windowed and fullscreen playback, with optional **auto-pause on subtitle hover**, **blur-while-playing audio training**, and **auto-pause at cue end**.
- **Server-Side Playback Tracking**: The client sends playback heartbeats (`POST /api/playback/heartbeat`) so the server knows what episode, position, playback speed, and state each client is currently studying.
- **Future-Ready Boundaries**:
  - SQLite tables (`users`, `user_settings`, `watch_sessions`) are already scoped by `user_id` (`local-default` today) so authentication and multi-user accounts can be layered on without rewriting schemas.
- **Server-Side Mining**: FFmpeg extracts audio clips and screenshots from the active stream via HTTP Range requests, and AnkiConnect updates the selected note while the browser continues playback.

---

## Running Locally

### Prerequisites
- Rust toolchain with `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`)
- `ffmpeg` on `PATH` for mining audio and screenshots. Embedded MKV subtitle extraction also uses `ffprobe`.
- For mining, Anki Desktop with the [AnkiConnect add-on](https://ankiweb.net/shared/info/2055492159), and Yomitan configured to add notes to Anki.
- Optional: [FlareSolverr](https://github.com/FlareSolverr/FlareSolverr) running locally (default `http://localhost:8191/v1`) for user-configured sources protected by Cloudflare.

### Install for Linux Desktop Launchers

Build the full production release (Rust server, WebAssembly frontend, and native tray launcher) and install standard XDG user integration (`~/.local/bin`, `~/.local/share/miiru`, hicolor icons, and `miiru.desktop`):

```sh
./scripts/install.sh
```

Re-running `./scripts/install.sh` cleanly updates the binaries, frontend assets, icons, and desktop entry without touching existing user data. To uninstall while preserving your database and settings:

```sh
./scripts/uninstall.sh
```

Once installed, launch **Miiru** from any freedesktop-compliant Linux launcher (rofi, fuzzel, wofi, Noctalia, KDE, GNOME, etc.) or run `miiru` (or `miiru --no-browser` for tray-only startup):
- Runs `miiru-server` in the background with a standard StatusNotifierItem (`Active`) system tray icon and desktop startup notification.
- Clicking the tray icon (or launching Miiru again while already running) opens `http://127.0.0.1:3000` in your default browser via `xdg-open` without spawning duplicates.
- Stores user data in `$XDG_DATA_HOME/miiru` (`~/.local/share/miiru`), optional config in `$XDG_CONFIG_HOME/miiru/config.json` (`~/.config/miiru/config.json`), and logs in `$XDG_STATE_HOME/miiru/miiru.log` (or `$XDG_DATA_HOME/miiru/logs/miiru.log`).

### Start the Server (Development)
`miiru-server`'s `build.rs` compiles `miiru-client` to WebAssembly and generates `wasm-bindgen` bindings automatically during `cargo build` / `cargo run`:

```bash
cargo run -p miiru-server
```

Then open **http://127.0.0.1:3000** in your browser (where Yomitan is installed).

Environment variables:
- `MIIRU_PORT` — HTTP port (default: `3000`)
- `MIIRU_DB_PATH` — SQLite database path (default: `./miiru.db` in a repo checkout with an existing database, otherwise `$XDG_DATA_HOME/miiru/miiru.db`)
- `MIIRU_DATA_DIR` — Runtime data directory for downloads, FlareSolverr, and YouTube cache
- `MIIRU_ASSETS_DIR` — Static frontend assets directory override
- `MIIRU_TRACKERS_FILE` — Optional path to a local JSON array of `TrackerConfig` objects loaded on startup (default: `$XDG_CONFIG_HOME/miiru/trackers.json` or `.miiru-trackers.json`, gitignored)
- `MIIRU_ANNOUNCE_TRACKERS` — Optional comma-separated list of announce URLs appended to synthesized magnet URIs when an indexer item provides an info hash
- `MIIRU_DISCORD_CLIENT_ID` — Optional Discord Application ID for local Discord Rich Presence updates (shows active media title, total words mined, and latest mined word)

---

## Watching, Local Files, YouTube & Watch Together

- Use the quick-play bar on the home page to play magnet links, `.torrent` URLs, **YouTube links** (prepared via `yt-dlp`), direct local filesystem paths, or pick a **Local File** directly from your device.
- **Watch together** uses your [Shinchoku](https://github.com/tensake/shinchoku) account. Connect it in **Settings → Shinchoku**, then test the connection or set your display name in **Settings → Watch together**. Press **Watch together** in the player to host a session (optionally protected by a random 6-character PIN code). Peers see active sessions under **Continue watching** tagged **Watching together**, automatically catch up with playback speedup after pausing to mine words (notifying the partner if paused over 20 seconds), and can click **Steal** on mined-word notifications to copy exact cards into their own Anki deck.
- Use **Download** in the player to review the episode, size, destination, and subtitles. Miiru defaults to `~/Documents/miiru/` on the server. Downloads include embedded tracks, matching torrent subtitle files, and copies of the loaded primary and translation tracks with their timing offsets. Open a completed download from **Downloaded episodes** on the home page. Mining from a download still uses the configured AnkiConnect service.
- **Settings → Player** controls hover pause, timeline chapter and opening/ending markers, automatic skipping, and next-episode autoplay. **Settings → Binds** changes the shortcuts shown in the player. Subtitle Picture-in-Picture uses the browser’s Document Picture-in-Picture feature.
- **Continue watching** shows titles played in the last 14 days. Older playback positions remain available when you reopen a title. The shelf shows an episode badge when AniList reports a newer aired episode for an ongoing series. Miiru checks at server startup and every six hours.

## Mining with Yomitan

1. Keep Anki Desktop open and go to **Settings → Mining & Anki**. The AnkiConnect URL is relative to the Miiru server. With both apps on the same machine, use `http://127.0.0.1:8765`.
2. Choose the same **Deck** and **Note type** as in Yomitan. Map the screenshot, sentence audio, sentence, word, or source to individual Anki fields, then click **Save Mining Settings**. Overwrite is on by default for mapped fields. Turn it off to fill only an empty field. Leave Yomitan’s definition field unmapped.
3. Play media with subtitles and add a card with Yomitan. By default (**Automatically enrich new Yomitan cards in Anki while watching**), Miiru detects the new Anki note automatically and attaches the screenshot, padded audio, and sentence from the matching subtitle cue (even if playback moved slightly ahead). You can still trigger manual capture anytime by pressing **U**, clicking the Update Anki button in the player, or clicking **Mine** on a cue row.

Miiru updates either the newly created note (in automatic mode) or the newest note in the configured deck. The note must match the configured note type. The screenshot uses the matched playback position (or cue midpoint for transcript rows). The clip uses the first audio track and respects subtitle timing offsets and the configured padding. The optional Word mapping uses text explicitly selected from the subtitle. Without a selection, Yomitan’s word stays as entered.


The **Source** field contains a local Miiru link to the same torrent, file, and timestamp. Miiru adds title tags and uses speaker metadata or name prefixes when available. **Settings → Subtitles** controls which Anki card states appear in the subtitle highlights. Add Kaishi or other **Reference decks** under **Settings → Mining & Anki** to include their headwords in vocabulary analysis. When you renew a leech from a reference deck, Miiru moves its reference-deck cards to the mining deck after updating the mapped media fields. Compatible fields are required.

**Episode statistics** lists subtitle word frequencies and i+1 candidates with seekable timestamps. Candidates use subtitle word segmentation and exact headword matching against the configured deck, so inflected forms can appear as unfamiliar words.

## Shinchoku and Statistics

The icon rail keeps Settings at the bottom. On narrow screens, navigation moves to the bottom edge.

### Kana practice

Open **Study → Kana** and type romaji to advance. Use **Options** to choose a script and practice mode. **Space** reveals the answer. **Enter** checks an answer explicitly. A missed card returns after three other prompts when the deck has enough alternatives. Options also holds the prompt font and adaptive practice controls. The three prompt fonts are included for offline use.

**Characters** opens the sound picker, which starts with the 46 Gojuon sounds. A sound selection applies to both scripts and also narrows Similar Pairs. Words uses a separate deck. **Reset session** clears the session counters. Lifetime accuracy, response times, and preferences are saved automatically and travel with **Settings → Backup & Restore**.

Statistics opens with Japanese learning progress, followed by the seven-day metric history. Bars appear in sequence, label nonzero values and highlight the inspected day. Longer ranges fit the plot width. Inspect a column or open **View chart data** for its exact value. Choose **Trend** for cumulative totals. The 30-day study breakdown compares active days across categories. Each day with a recorded increase counts once per category. Changing the date range moves shared days into position. **Forecasts** plots recorded vocabulary and kanji totals, then extends them using up to 90 days of net growth. Hover, tap, or use the arrow keys to inspect dates and milestone markers. Colored JLPT intervals above the plot span the completion months estimated from up to 90 days of growth and the last 30 days when enough recent readings exist. Each estimate waits for both words and kanji, plus immersion when selected. The Today guide separates solid recorded lines from dotted projections. Switch between all milestones and the next 90 days, or expand **View chart data** for milestone dates and exact readings. The bullseye marks your custom goal. Hover inside a band for its level or near the goal to snap to its reading. In Goal estimate, enter a custom words/day pace to model the personal goal. Clear it to use your measured pace. Change both goals together to estimate when the last target will be reached. A projection needs at least 14 days of pace history. With **Viiset**, **Include immersion hours** adds listening, watching and reading time to the calendar and estimates. The optional planning targets scale the 1,500-hour Viiset goal by each level’s vocabulary target (120, 225, 563, 900 and 1,500 hours from N5 to N1). **Watch & Mining** ranks titles by watch time and pairs mined terms with their source and later encounters. In **Log Entry**, select a metric tile to enter its hours, count, or percentage.

In **Settings → Shinchoku**, enter your [Shinchoku](https://github.com/tensake/shinchoku) server URL and account credentials. Choose **Test Connection**, then **Save Shinchoku Settings**. Use a Shinchoku version with the v1 telemetry API, finish account setup in Shinchoku, and use HTTPS for remote servers. Keep Miiru settings backups private because they include credentials.

- **Send playback and mining telemetry** records active playback intervals, completed pauses, and the first successful capture of an Anki note with an identified term. Capturing the same note again updates its Miiru history. Episode starts and finishes include the title, playback speed and subtitle settings, with genres and Japanese cast from AniList when the title matches. Completed watches include free-flow subtitle counts, word and kanji frequencies, and speech-style markers. Mining events include the captured term, example sentence and timestamped source link.
- **Send the watch-time metric** adds elapsed Japanese watching hours to Shinchoku. Leave it off if another integration already tracks those sessions. Anki can continue supplying vocabulary and kanji totals.
- **Statistics** displays Shinchoku’s Miiru activity for today and the last 30 days (UTC), top videos, and Japanese progress across connected sources. Use the learning curve’s metric and range controls to inspect individual dates. Search **Mined words** by term, phrase or exact source link. **Sync mining history** imports past local captures. **Sync Anki retention** reads review answers while Anki is open and queues episode-level totals for Shinchoku.

The Favourites badge shows the share of sampled Japanese subtitle tokens matching reviewed Anki headwords when each episode was watched. The episode-end panel counts words in the subtitle track and shows free-flow viewing when enough lines were observed. Episode analysis uses the primary track displayed for the most playback time.

**Settings → Player → Normalize playback audio** is on by default and uses real-time compression to reduce volume swings.

Both uploads are optional. Miiru queues completed events locally and retries delivery when Shinchoku is temporarily unavailable. Uploads start after you enable them. Intervals are attributed to their start date.

---

## Roadmap

### Phase 1 — Core Player, Sources, Subtitles & Settings (`v0.1`)
- [x] Cargo workspace (`miiru-shared`, `miiru-client`, `miiru-server`) with automated WASM build via `build.rs`
- [x] Main Page: **Find titles** with tracker and release filters, **Open link or path** for direct playback, **Local file** for uploads, series-grouped **Continue watching** resume cards, and **Favourites / Save for Later** cards
- [x] Ephemeral Range Streaming: `librqbit` HTTP Range (`206 Partial Content`) video streaming with bounded RAM/spill piece cache (no permanent download) and natural episode ordering starting at Episode 1
- [x] YouTube-Style Video Player: Single-row icon-only Lucide controls with hotkey tooltips, **Previous/Next Episode (`P` / `N`)** controls, auto-hiding controls after inactivity (with subtitles moving cleanly above/below), global keyboard shortcuts, fullscreen `Esc` state sync, speed selector (`0.25x`–`2.0x`), multi-file switcher, auto-scrolling cue sidebar, Favourite toggle, and persisted subtitle/timestamp state across navigation
- [x] Yomitan-Compatible Subtitles: Selectable DOM subtitle overlay (including in fullscreen), always-visible subtitle picker & timing offset below the player, automatic episode subtitle fetching (Jimaku.cc / embedded MKV, enabled by default), release/duration-aware ranking, ASS tag stripping, blur-while-playing audio training mode (`Shift+B`, unblurred on hover/pause), auto-pause at cue end (`Q`), hidden secondary translation subtitles (hold `T` or button to peek, `Shift+T` to pin), and local `.srt`/`.ass`/`.vtt` loader
- [x] Subtitle Provider Integration: **Jimaku.cc** API search, episode filtering, API key configuration, and one-click subtitle loading
- [x] Settings Page (left tab sidebar + right configuration panel, and unsaved-changes confirmation modal):
  - [x] **Themes**: 13 dark, light, and system palettes powered by [aikyatchi](https://github.com/tensake/aikyatchi) (Essentials Dark/Light/System, Catppuccin Mocha/Macchiato/Frappé/Latte, Rosé Pine/Moon/Dawn, GitHub Dark, Tokyo Night, Gruvbox) with live card previews
  - [x] **Trackers & FlareSolverr**: Direct **Magnet Links** out of the box, user-configured **RSS Indexer**, **HTML Indexer**, custom RSS & Torznab sources (in-app or via `.miiru-trackers.json`), automatic/per-source **FlareSolverr** Cloudflare bypass, and one-click local **FlareSolverr install & auto-run**
  - [x] **Subtitles**: Jimaku.cc API key & base URL, connection test, font size, bottom offset, text/background/outline colors, transparency sliders, ASS tag stripping, and blur-subtitles training mode
  - [x] **General & Player**: Stream cache budget, default playback speed, seek step, auto-hide controls timeout, optional seek buttons, automatic episode subtitle fetching, Yomitan hover-pause, auto-pause at cue end, silence/OP/ED speed controls, and playback preferences
  - [x] **Mining & Anki**: AnkiConnect URL, automatic enrichment toggle, deck & note type selection, field mapping (including `sentence_translation` placeholder), per-field overwrite toggles, audio padding, and screenshot format
  - [x] **Watch together**: Shinchoku-powered matchmaking, catch-up playback sync, >20s pause notifications, 6-character PIN codes, and one-click card **Steal**
  - [x] **Discord Rich Presence**: Live local IPC activity showing Miiru, current title, total words mined, and latest mined word
  - [x] **Backup & Restore**: Export and import settings as `.json` files
- [x] Server-Side Playback State Tracking: Persistent SQLite `watch_sessions` (position, selected episode, primary & secondary subtitle tracks, and timing offsets) updated via client heartbeats and cached metadata/favourites

### Phase 2 — Mining & AnkiConnect (`v0.2`)
- [x] Server-side FFmpeg audio clips with configurable padding and full-resolution screenshots
- [x] AnkiConnect updates for notes created with Yomitan, with deck and field mapping
- [x] Automatic Yomitan card enrichment + manual `U` shortcut, per-cue mining from the subtitle transcript, and on-the-fly cue bookmarking (`B`) with a Bookmarks modal to review, jump to playback, or mine later
- [ ] Direct creation of new Anki notes from Miiru

### Phase 3 — Accounts, Authentication & Sync (`v0.3`)
- [ ] User registration and session authentication layered onto the existing `user_id`-scoped SQLite tables
- [ ] Per-user theme, source configuration, Jimaku API key, and cross-device playback resume sync
- [ ] Optional browser-compatible remuxing/transcoding fallback for unsupported codecs (e.g. HEVC / 10-bit MKV)

Enable **Encrypt new logs** in Shinchoku under **Settings → Data**, then enter the same account password in Miiru's Shinchoku settings. Miiru encrypts new metric and telemetry uploads on the Miiru host while the setting is on. Existing logs keep their original format. View encrypted entries in Shinchoku's **Learning data**. Server-generated reports and search use readable entries.
