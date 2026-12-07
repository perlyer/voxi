<p align="center">
  <a href="https://github.com/perlyer/voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Voxi logo" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">The privacy-first local call &amp; meeting recorder, offline Whisper / GigaAM v3 transcription, and AI meeting memory.</p>

<p align="center">
  <a href="https://github.com/perlyer/voxi/releases/latest"><strong>Download</strong></a> ·
  <a href="#macos">macOS</a> ·
  <a href="#windows">Windows</a> ·
  <a href="#linux">Linux</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="https://perlyer.github.io/voxi/">Website</a> ·
  <a href="README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/perlyer/voxi/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/perlyer/voxi/ci.yml?branch=main&style=flat-square&label=CI&color=2ea44f"></a>
  <a href="https://github.com/perlyer/voxi/releases"><img alt="Release" src="https://img.shields.io/github/v/release/perlyer/voxi?style=flat-square&label=Release&color=3b82f6"></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/github/license/perlyer/voxi?style=flat-square&label=License&color=64748b"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-ff6b00?style=flat-square">
</p>

<p align="center">
  <img src="./.github/readme/hero.png" width="100%" alt="Voxi desktop app with dual-track speaker waveform, speaker filters, and local transcription" />
</p>

**Voxi** silently records Zoom, Google Meet, Microsoft Teams, Discord, and browser calls into two lossless FLAC tracks (`You` / `Other`) and transcribes speech **100% offline** via `whisper.cpp` or Sber **GigaAM v3** (`sherpa-onnx`). Audio, transcripts, SQLite FTS5 search, local LLM AI meeting notes, Obsidian Markdown exports, and the cross-call knowledge graph stay on your machine with zero bots, zero cloud, and zero telemetry.

## What's inside (v0.2.0)

- **Native capture across 3 OSes.** ScreenCaptureKit on macOS, WASAPI loopback on Windows (no virtual audio cables), and PipeWire / PulseAudio monitor on Linux, backed by an append-only crash-safe FLAC spool.
- **Two local speech engines.** `whisper.cpp` (Apple Metal / NVIDIA CUDA / CPU) for 90+ languages and **GigaAM v3** (`RNN-T` / `CTC` via `sherpa-onnx`) with top-tier Russian accuracy and punctuation.
- **Dual-track audio player.** Synchronized `You` / `Other` playback with an alternating speaker-colored waveform, track toggles, `1×`–`2×` speed, timestamp seek, and keyboard shortcuts (`Space`, `←` / `→`).
- **Speaker labels & filters.** Multi-speaker color distinction, inline click-to-rename persisted to Markdown/JSON/FTS5, and 1-click speaker filter chips.
- **Optional AI Summary & built-in `llama-server`.** Structured summaries, clickable key moments `[MM:SS]`, action items, and meeting presets (`Auto`, `Daily`, `1-on-1`, `Client`, `Interview`). Works with Ollama, LM Studio, cloud APIs, or the built-in managed `llama.cpp` runner with 1-click GGUF downloads (`Qwen3`, `Gemma 3`).
- **Ask Voxi & Knowledge Graph.** Chat across a single call or your entire archive with clickable `[MM:SS]` citations, explore cross-call entity links interactively on HTML5 Canvas, batch-analyze the archive, and export linked Markdown notes directly to **Obsidian**.
- **System tray & global shortcut.** Toggle recording from any app with `⌘⇧0` (`Ctrl+Shift+0`) or the menu bar tray icon.

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/graph.png" width="100%" alt="Interactive Knowledge Graph connecting calls, projects, people, and topics" />
      <p align="center"><sub><strong>Knowledge Graph &amp; Batch AI</strong> — interactive entity connections + archive analysis</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Voxi Settings for Whisper, GigaAM v3, local llama.cpp, and AI providers" />
      <p align="center"><sub><strong>Engines, Models &amp; AI</strong> — Whisper, GigaAM v3, Ollama, LM Studio, or built-in llama.cpp</sub></p>
    </td>
  </tr>
</table>

## Install

Download the installer for your OS from [Releases](https://github.com/perlyer/voxi/releases/latest) (**no terminal setup needed if using GigaAM v3 (`sherpa-onnx`) — it downloads in 1 click inside Settings on all 3 platforms**):

| Platform | Package | Speech Engines |
|---|---|---|
| **macOS** (Apple Silicon) | `.dmg` | Built-in `sherpa-onnx` (GigaAM v3) + optional `brew install whisper-cpp` (Metal) |
| **Windows** (x64) | `.exe` / `.msi` | Built-in 1-click downloads in Settings (`whisper.cpp` CPU/CUDA + `sherpa-onnx`) |
| **Linux** (x64) | `.AppImage` | Built-in `sherpa-onnx` (GigaAM v3) + optional `whisper-server` in `PATH` |

<a name="macos"></a>
### macOS (Apple Silicon)
1. *(Optional — skip this step if using built-in 1-click GigaAM v3)* Install `whisper.cpp` with Metal acceleration:
   ```bash
   brew install whisper-cpp
   ```
   *(For built-in managed local LLMs, optionally install `brew install llama.cpp`.)*
2. Open the `.dmg`, drag **Voxi.app** to **Applications**, and on first launch (ad-hoc signed open-source build) either click **System Settings → Privacy &amp; Security → Open Anyway** or run:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
3. Grant **Microphone** and **Screen &amp; System Audio Recording** permissions, then download a Whisper or GigaAM model in **Settings**.

<a name="windows"></a>
### Windows
1. Run the installer from [Releases](https://github.com/perlyer/voxi/releases/latest) (if SmartScreen appears for an unsigned build, click **More info → Run anyway**).
2. Open **Settings** in Voxi, download `whisper.cpp` (**CPU** or **NVIDIA CUDA**) or `sherpa-onnx`, and pick a speech model.
   *(Requires [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) and a CPU with AVX.)*

<a name="linux"></a>
### Linux
1. Run the `.AppImage` from [Releases](https://github.com/perlyer/voxi/releases/latest) and download `sherpa-onnx` (GigaAM v3) directly in **Settings**, or install `whisper-server` from `whisper.cpp` into `PATH`.
2. Voxi captures your default microphone and PipeWire/PulseAudio default sink `.monitor`.

## Speech Models

| Model | Engine | Size | Best For |
|---|---|---|---|
| **Base** | `whisper.cpp` | 148 MB | Fastest transcription on any CPU |
| **Small** | `whisper.cpp` | 488 MB | Balanced multilingual accuracy |
| **Large v3 Turbo** | `whisper.cpp` | 574 MB | Fast high accuracy on Metal / CUDA |
| **Podlodka Turbo RU** | `whisper.cpp` | 1,620 MB | Russian fine-tune of Large v3 Turbo |
| **Large v3** | `whisper.cpp` | 3,095 MB | Maximum multilingual capacity |
| **GigaAM v3 E2E RNN-T** | `sherpa-onnx` | ~225 MB | Best Russian speech recognition + punctuation |
| **GigaAM v3 E2E CTC** | `sherpa-onnx` | ~220 MB | Fast Russian speech + punctuation on CPU |

All downloadable Whisper/GigaAM assets are verified against pinned **SHA-256** checksums.

## FAQ

- **Does Voxi join my Zoom, Meet, or Teams call as a bot?**  
  No. Voxi captures local microphone and system audio at the OS level (`ScreenCaptureKit`, `WASAPI loopback`, `PipeWire`), so it works silently with any meeting app, Discord, Telegram, or browser tab without notifying or joining calls.
- **Can Voxi run 100% offline without cloud API keys?**  
  Yes. Transcription (`whisper.cpp` and `GigaAM v3`), full-text search (SQLite FTS5), and AI summaries (built-in `llama-server`, Ollama, or LM Studio) all run locally on your machine.
- **How does Obsidian export work?**  
  Voxi exports structured Markdown notes with summaries, action items, speaker transcripts, `[MM:SS]` timestamps, and entity links directly into your Obsidian vault.
- **Why do macOS or Windows show a security prompt on first launch?**  
  Open-source releases use ad-hoc signing instead of paid Apple Developer ID / EV certificates. Every release includes `.sha256` checksums for verification.

## Development

Prerequisites: Rust `1.80+`, Node.js `20+`, and on Ubuntu/Debian:
```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libpulse-dev pkg-config libssl-dev libasound2-dev
```

Run checks and start dev mode:
```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run typecheck
npm --prefix apps/desktop test -- --run
npm --prefix apps/desktop run build

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix apps/desktop run tauri dev
```

## License

Source code is licensed under the [MIT License](./LICENSE).
