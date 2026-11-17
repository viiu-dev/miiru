# Miiru (観る)

A local-first **language-learning media player and Japanese vocabulary mining tool** built with **Rust** (Axum + `librqbit` + SQLite) on the backend and **Leptos (WebAssembly)** in the browser.

Because **Yomitan** runs inside your web browser, Miiru serves a fast local web application on `http://127.0.0.1:3000` with selectable DOM subtitle overlays (including inside fullscreen mode), HTTP Range torrent streaming without permanently downloading files, and server-side playback tracking.

---

## Disclaimer

Miiru is a general-purpose language-learning media player. **No media files, torrent trackers, indexers, or copyrighted content are bundled, hosted, provided, or endorsed by this project.** Out of the box, only direct local/magnet link input is enabled; any external RSS, Torznab, or HTML indexers must be explicitly configured by the user in Settings or via a local gitignored configuration file. You are solely responsible for ensuring you have the legal right to access and stream any media or sources you configure.

---

## Architecture

Miiru is structured as a three-crate Cargo workspace so the client, server, and future mining/auth extensions stay cleanly separated:

```text
crates/
├── miiru-shared/   # Shared domain types, Catppuccin/Rosé Pine palettes, SRT/VTT/ASS subtitle parser
├── miiru-client/   # Leptos 0.8 CSR WebAssembly SPA (Search, Player + Yomitan DOM overlay, Settings)
└── miiru-server/   # Axum HTTP API, librqbit ephemeral torrent streaming, trackers, FlareSolverr, Jimaku.cc, SQLite
```

### Key Design Decisions
- **Stream, Don't Download**: Torrents are added to `librqbit` with `only_files: Some(Vec::new())` and a custom `EphemeralStreamStorage` backend. Only pieces in the active player's lookahead window (or sought range) are fetched into a bounded RAM cache (with an ephemeral temp spill file that is deleted automatically when the stream closes).
- **Browser + Yomitan First**: Subtitles (`.srt`, `.vtt`, `.ass`/`.ssa`) are parsed into clean selectable DOM text (`<div class="miiru-subtitle-overlay">`) inside the fullscreen player container so Yomitan can scan Japanese text in both windowed and fullscreen playback, with optional **auto-pause on subtitle hover**.
- **Server-Side Playback Tracking**: The client sends playback heartbeats (`POST /api/playback/heartbeat`) so the server knows what episode, position, playback speed, and state each client is currently watching/listening to.
- **Future-Ready Boundaries**:
  - SQLite tables (`users`, `user_settings`, `watch_sessions`) are already scoped by `user_id` (`local-default` today) so authentication and multi-user accounts can be layered on without rewriting schemas.
  - `crates/miiru-server/src/mining.rs` defines the `MiningBackend` contract and `/api/mining/*` routes for adding built-in `asbplayer`-style audio/frame capture and AnkiConnect export in Milestone 2.

---

## Running Locally

### Prerequisites
- Rust toolchain with `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`)
- `ffmpeg` and `ffprobe` on `PATH` (for extracting embedded MKV subtitle tracks; optional for external `.srt`/`.ass` or Jimaku.cc subtitles)
- Optional: [FlareSolverr](https://github.com/FlareSolverr/FlareSolverr) running locally (default `http://localhost:8191/v1`) for user-configured sources protected by Cloudflare

### Start the Server
`miiru-server`'s `build.rs` compiles `miiru-client` to WebAssembly and generates `wasm-bindgen` bindings automatically during `cargo build` / `cargo run`:

```bash
cargo run -p miiru-server
```

Then open **http://127.0.0.1:3000** in your browser (where Yomitan is installed).

Environment variables:
- `MIIRU_PORT` — HTTP port (default: `3000`)
- `MIIRU_DB_PATH` — SQLite database path (default: `miiru.db`)

---

## Roadmap

### Phase 1 — Core Streaming, Trackers, Subtitles & Settings (`v0.1`)
- [x] Cargo workspace (`miiru-shared`, `miiru-client`, `miiru-server`) with automated WASM build via `build.rs`
- [x] Main Page: Unified search bar for user-configured sources, direct Magnet / `.torrent` quick-play, and anime-grouped "Currently Watching" resume cards (most recently watched episode per anime)
- [x] Ephemeral Torrent Streaming: `librqbit` HTTP Range (`206 Partial Content`) video streaming with bounded RAM/spill piece cache (no permanent download) and natural episode ordering starting at Episode 1
- [x] YouTube-Style Video Player: Single-row icon-only Lucide controls with hotkey tooltips, auto-hiding controls after inactivity (with subtitles moving cleanly above/below), global keyboard shortcuts, fullscreen `Esc` state sync, speed selector (`0.25x`–`2.0x`), multi-file episode switcher, auto-scrolling cue sidebar, and persisted subtitle/timestamp state across navigation
- [x] Yomitan-Compatible Subtitles: Selectable DOM subtitle overlay (including in fullscreen), always-visible subtitle picker & timing offset below the player, automatic episode subtitle fetching (Jimaku.cc / embedded MKV, enabled by default), ASS tag stripping, and local `.srt`/`.ass`/`.vtt` loader
- [x] Subtitle Provider Integration: **Jimaku.cc** API search, episode filtering, API key configuration, and one-click subtitle loading
- [x] Settings Page (left tab sidebar + right configuration panel, and unsaved-changes confirmation modal):
  - [x] **Themes**: Catppuccin (`Mocha`, `Macchiato`, `Frappé`, `Latte`) and Rosé Pine (`Main`, `Moon`, `Dawn`) with official palettes
  - [x] **Trackers & FlareSolverr**: Direct **Magnet Links** out of the box, user-configured **RSS Indexer**, **HTML Indexer**, custom RSS & Torznab sources, automatic/per-source **FlareSolverr** Cloudflare bypass, and one-click local **FlareSolverr install & auto-run**
  - [x] **Subtitles**: Jimaku.cc API key & base URL, connection test, font size, bottom offset, text/background/outline colors, transparency sliders, and ASS tag stripping
  - [x] **General & Player**: Stream cache budget, default playback speed, seek step, auto-hide controls timeout, optional seek buttons, automatic episode subtitle fetching, Yomitan hover-pause, and future mining preferences
  - [x] **Backup & Restore**: Export and import settings as `.json` files
- [x] Server-Side Playback State Tracking: Persistent SQLite `watch_sessions` (position, selected episode, subtitle track, and timing offset) updated via client heartbeats

### Phase 2 — Built-in `asbplayer` Mining & AnkiConnect (`v0.2`)
- [ ] FFmpeg audio clip slicing around active subtitle cues (with configurable padding)
- [ ] High-resolution video frame screenshot capture at cue timestamp
- [ ] Direct **AnkiConnect** card creation / audio+image attachment from the player & Yomitan workflow
- [ ] One-key mining shortcuts inside the player and subtitle transcript sidebar

### Phase 3 — Accounts, Authentication & Sync (`v0.3`)
- [ ] User registration and session authentication layered onto the existing `user_id`-scoped SQLite tables
- [ ] Per-user theme, tracker, Jimaku API key, and cross-device playback resume sync
- [ ] Optional browser-compatible remuxing/transcoding fallback for unsupported codecs (e.g. HEVC / 10-bit MKV)
