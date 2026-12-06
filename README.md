<div align="center">

<img src="assets/taiko-rs.png" width="112" alt="taiko.rs logo">

# taiko.rs

**A small, fast taiko client for osu! beatmaps, written in Rust.**

Linux (Wayland) · Windows · macOS · Android

[![Download](https://img.shields.io/badge/download-latest-EB452C?style=flat-square)](https://github.com/taiko-rs/taiko-rs/releases/tag/latest)
[![Website](https://img.shields.io/badge/website-rstaiko.auneu.space-2B2D42?style=flat-square)](https://rstaiko.auneu.space)
[![Discord](https://img.shields.io/badge/discord-join-5865F2?style=flat-square)](https://discord.gg/6JUm46p9Zz)
[![Boosty](https://img.shields.io/badge/boosty-support-F15F2C?style=flat-square)](https://boosty.to/taiko.rs)
[![Build](https://img.shields.io/github/actions/workflow/status/taiko-rs/taiko-rs/release.yml?branch=worktree-taiko-client&style=flat-square&label=build)](https://github.com/taiko-rs/taiko-rs/actions/workflows/release.yml)
[![Downloads](https://img.shields.io/github/downloads/taiko-rs/taiko-rs/total?style=flat-square&color=438EAD)](https://github.com/taiko-rs/taiko-rs/releases)
![Rust](https://img.shields.io/badge/made%20with-Rust-FCB806?style=flat-square)

<img src="assets/readme/rails.png" alt="The Spiral, U-Turn and Mania mods" width="100%">

</div>

## Install

| Platform | |
| --- | --- |
| 🐧 **Linux** | `curl -fsSL https://raw.githubusercontent.com/taiko-rs/taiko-rs/worktree-taiko-client/install.sh \| sh` |
| 🪟 **Windows** | run [`taiko-rs-windows-x64-setup.exe`](https://github.com/taiko-rs/taiko-rs/releases/download/latest/taiko-rs-windows-x64-setup.exe), or in PowerShell: `irm https://raw.githubusercontent.com/taiko-rs/taiko-rs/worktree-taiko-client/install.ps1 \| iex` |
| 🍎 **macOS** | `curl -fsSL https://raw.githubusercontent.com/taiko-rs/taiko-rs/worktree-taiko-client/install.sh \| sh` (11+, Apple silicon or Intel) |
| 🤖 **Android** | grab `taiko-rs-android.apk` from the [latest release](https://github.com/taiko-rs/taiko-rs/releases/tag/latest) (8.0+, arm64) |

No root or admin needed. It finds your osu! Songs folder (osu-winello and Wine too); if yours is
somewhere else, point it there in Settings → Library. You can also drop `.osz` files in. The game updates itself (**Ctrl+U**) and shows what's new. Dev builds are one switch away in
Settings → Updates.

## Highlights

- **Smooth and accurate.** The game clock is steered by the audio device, keys are timestamped on
  their own thread, and everything is drawn in one GPU call. Audio goes out through PipeWire,
  WASAPI or AAudio with low latency.
- **Your osu! & `.tja` library.** Taiko maps, osu!standard converts, and `.tja` charts, with
  lazer's conversion and hit windows, osu!'s star ratings, and collections and play history from
  osu!stable.
- **Journey mode.** An endless map feed tailored to your skill — from warm-up charts up to
  high-BPM challenges, without mashing F2.
- **Collaborative map editor.** Map one set together in real time with live cursors, collab parts,
  guest difficulties and modding notes right in the editor.
- **78 mods.** osu!'s and lazer's mods, plus taiko.rs's own: scroll and SV experiments, visual
  tricks, lanes bent into rails, a moving playfield, and Multiverse's eight playfields, each with
  its own note colours, shapes, speed and mods. **C** in the mod select customizes the mods that have
  settings (Multiverse, Shapeshift) while they are on. Press **R**
  in the mod select for a playable random set.
- **Online.** Lobbies on the taiko.rs server or direct P2P, live scoreboards, spectating, friends,
  chat, watching friends' solo plays, and everyone's replays from the online leaderboards.
- **pp like osu!.** A live pp counter while you play, and a results screen with osu!'s
  performance breakdown (and the song playing on). Click any score, local or online, for its
  results, its replay and a video of it.
- **Everything else.** osu! skins (every part of the playfield, mixed from several if you like), map downloads from mirrors, local replays with video export,
  offset calibration, a custom playfield size, UI colours and Discord status.

## Keys

| | | | |
| --- | --- | --- | --- |
| `D` `F` `J` `K` | rim · don · don · rim | `F1` | mods |
| `Esc` | pause | `F2` | random song |
| `` ` `` / `Ctrl+R` | restart | `[` `]` | speed −/+ |
| `Space` | skip intro | `F3` `F4` | scroll speed |
| `Tab` | songs ⇄ settings | `F9` | friends & chat |
| `Shift+Tab` | hide the interface in a song | `Ctrl+C` `Ctrl+V` | copy · paste |
| `Ctrl+O` | settings, from anywhere | | |

Everything is clickable too. Every key here can be moved (Ctrl, Alt and Shift included) or taken
away in Settings → Input, and on touch screens the screen becomes four drum columns. Gamepads and
drum controllers play too (L1 · L2 · R2 · R1 by default): to use other buttons, pick a drum key in
Settings → Input and hit the button.

## Build

```sh
cargo build --release
./target/release/taiko-rs              # your osu! Songs folder
./target/release/taiko-rs map.osz      # or any .osz / .osu / folder
```

You'll need `clang` and the PipeWire headers (or build with `--no-default-features` for ALSA
only). The APK is built with `android/build-apk.sh`. The online server is developed separately.

Pull requests build the app, run lint and tests before merging; see [CI checks](docs/ci.md).

## Support

taiko.rs is free and stays free, with nothing locked behind payment. Its servers are paid for out of
pocket; if you'd like to chip in, it's on [Boosty](https://boosty.to/taiko.rs). Playing, reporting
bugs and sharing maps help just as much.

## License

MIT, see [LICENSE](LICENSE); libraries and assets in [THIRD-PARTY.md](THIRD-PARTY.md). taiko.rs is
not affiliated with or endorsed by ppy Pty Ltd ("osu!" is their trademark). It plays the beatmaps
and skins you already have and bundles none of osu!'s.

<div align="center">
<sub>📖 The <a href="docs/README.md">full guide</a> covers every setting, mod and screen.</sub>
</div>
