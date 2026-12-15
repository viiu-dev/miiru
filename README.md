<p align="center">
  <img src="desktop/icons/hicolor/128x128/apps/miiru.png" width="76" alt="観">
</p>
<h1 align="center">Miiru</h1>
<p align="center">
  <strong>Learn Japanese from the scenes you want to remember.</strong><br>
  A local-first video player for sentence mining with Yomitan and Anki.
</p>
<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/guide.md#connect-anki">Anki setup</a> ·
  <a href="docs/guide.md#shortcuts">Shortcuts</a> ·
  <a href="docs/guide.md">Guide</a>
</p>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/player.png">
  <img src="docs/showcase.gif" width="100%" alt="Miiru playing a sunset scene. The viewer reveals the translation of “海がきらきらしてるね。”, bookmarks the line and resumes playback as the transcript follows along.">
</picture>

Hear a word like **きらきら**? Look it up in the subtitles with
[Yomitan](https://yomitan.wiki/) and add it to Anki. Miiru can attach the
sentence, audio clip, screenshot and a link back to that exact moment.

## While you watch

- **Look up words in place.** Subtitles stay selectable, even in fullscreen.
  Hover to pause, or blur the text to practice listening first.
- **Replay a line.** Search the transcript, loop a sentence with <kbd>L</kbd>,
  hold <kbd>T</kbd> to peek at the translation, or press <kbd>B</kbd> to bookmark the line.
- **Study between episodes.** Explore grammar from the transcript, practice
  kana and conjugation, or track your progress with Shinchoku.

## Quick start

Install [Rust via rustup](https://rustup.rs/), a C toolchain and FFmpeg.
From a terminal:

```sh
git clone https://github.com/viiu-dev/miiru.git
cd miiru
rustup target add wasm32-unknown-unknown
cargo run --locked -p miiru-server
```

Open **[127.0.0.1:3000](http://127.0.0.1:3000)** and choose **Local file**.
To add subtitles, open **Player tools → Subtitles → Local file**.
You can start watching without Anki or an account.

For a Linux desktop launcher, [install Miiru locally](docs/guide.md#linux-desktop).
Bring your own media. Miiru includes no videos or preconfigured search indexers.

---

Built with Rust, Leptos, WebAssembly and SQLite. [GPL-3.0](LICENSE) ·
[Third-party notices](THIRD_PARTY_NOTICES.md)
