<p align="center">
  <a href="https://github.com/perlyer/voxi">
    <img src="./.github/readme/logo.png" width="80" height="80" alt="Voxi logo" />
  </a>
</p>

<h1 align="center">Voxi</h1>

<p align="center">The privacy-first local call &amp; meeting recorder, built-in offline GGUF transcription (Parakeet v3 / GigaAM v4 / Qwen3-ASR / Whisper), audio import, smart screenshot alignment, and visual meeting memory.</p>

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

**Voxi** silently records Zoom, Google Meet, Microsoft Teams, Discord, Telegram, and browser meetings into two lossless FLAC tracks (`You` / `Other`), imports &amp; transcribes existing audio/video files, captures key visual context on screen without recording heavy video, and transcribes speech **100% offline** via its built-in **Universal GGUF** engine (`transcribe-cpp` with Apple Metal — 15 curated models including Parakeet v3, GigaAM v4, Qwen3-ASR, Canary, Cohere, and Whisper Turbo) plus legacy `whisper.cpp` and `sherpa-onnx`. Audio, aligned call screenshots, OCR text, SQLite FTS5 search, Markdown meeting notes, Ask Voxi 2.0 Q&amp;A, Push-to-Talk dictation, speaker diarization, and Obsidian exports stay on your machine with zero bots, zero cloud, and zero telemetry.

## What's inside (v0.6.0)

- **Built-in Universal GGUF speech engine (zero external binaries).** Ships with `transcribe-cpp` (Apple Metal on Apple Silicon, CPU everywhere) and 15 curated SHA-256 verified models (`Parakeet TDT v3 / Ultra`, `GigaAM v4 / v3`, `Qwen3-ASR 0.6B / 1.7B`, `Canary 1B v2`, `Whisper Small / Medium / Large v3 Turbo`, `Cohere Transcribe 2 / Nano`, `SenseVoice Small`, `Moonshine Base`), plus custom `.gguf` file support and automatic idle RAM/VRAM unloading. Legacy `whisper.cpp` and `sherpa-onnx` remain available.
- **Audio &amp; video file import.** Import and transcribe existing recordings (`.mp3`, `.m4a`, `.mp4`, `.wav`, `.flac`, `.ogg`, `.aiff`, `.aac`, `.mov`, plus `.webm`/`.opus` via local `ffmpeg` when installed) via the **Import Audio** button or drag-and-drop into the window.
- **Native bot-free capture &amp; microphone selection across 3 OSes.** ScreenCaptureKit on macOS, WASAPI loopback on Windows (no virtual audio cables), and PipeWire / PulseAudio monitor on Linux, backed by a crash-safe append-only FLAC spool. Pick a preferred microphone, a dedicated macOS clamshell-lid microphone, and get a quality warning when using Bluetooth/AirPods headsets.
- **Smart low-memory screen capture &amp; post-call alignment (opt-in).** Instead of recording gigabytes of video, Voxi computes a lightweight visual diff (`~58 KB` per check) at `0.5–1 Hz`, deduplicates revisited tabs/slides, and waits until transcription completes to match frames against spoken cues (*"look at this slide"*, *"here is the chart"*, *"на экране"*), speech activity, and native OS **OCR** (`Apple Vision` / `Tesseract`)—configurable right inside the 5-step first-run onboarding wizard.
- **Screenshot gallery, zoom &amp; annotation HUD.** Browse screenshots with a filmstrip slider, zoom (`100%–500%`) and pan, mark up with arrows, boxes, pen, highlighter, text callouts, and destructive **pixelate / solid redaction** before copying PNGs, exporting, or sending to an optional Vision LLM. Privacy guardrails automatically skip password managers, private windows, and your excluded apps list.
- **Post-processing &amp; hooks.** Optional RU/EN filler-word removal, upgraded n-gram fuzzy custom vocabulary, and executable post-transcription hooks (`hooks/transcription`).
- **Dual-track audio player, speakers &amp; filters.** Synchronized `You` / `Other` playback with an alternating speaker-colored waveform, track toggles, `1×`–`2×` speed, clickable screenshot markers on the scrub bar, inline speaker rename, and 1-click speaker filter chips.
- **Transparent AI Templates, Project Rules, Built-in AI Configurator &amp; MCP (`Voxi --mcp`).** Dedicated **Templates** tab with visible, editable Markdown templates (`Summary`, `Task List`, `Roadmap`, or import any `.md` example), **Project Rules** (auto-match calls by keywords, run project-specific templates, and auto-export `.md` copies into the project folder), a native **Configure with AI** assistant with safe diff preview before applying, and a local stdio **MCP server (`Voxi --mcp`)** for Cursor / Claude Desktop / Antigravity (API keys redacted). Works with **Apple Intelligence** (macOS 26+), Ollama, LM Studio, cloud APIs, or built-in `llama-server`.
- **Ask Voxi 2.0, Markdown Notes workspace &amp; Obsidian export.** Full-text search across spoken transcripts, user memos, and on-screen OCR (`SQLite FTS5`), multi-call Q&amp;A with project/date/call scopes and clickable `[MM:SS]` citations, live memo bookmarks during calls, batch archive AI analysis, system-wide Push-to-Talk voice dictation, flexible offline/HTTP speaker diarization, local calendar Pre-Meeting Briefs, JSON webhooks, and **Obsidian** Markdown export with embedded annotated screenshots.
- **System tray, customizable global shortcuts, autostart &amp; retention.** Rebind every global shortcut in Settings → Shortcuts, enable autostart on login, launch minimized (`--start-hidden`), trigger recording via CLI (`--toggle-recording`), enable subtle start/stop sound cues, set auto-retention cleanup (`retention_days`), and get automatic background update checks:
  - `⌘⇧0` / `Ctrl+Shift+0` — Start / Stop recording *(customizable)*
  - `⌘⇧9` / `Ctrl+Shift+9` — Quick screenshot *(customizable)*
  - `⌘⇧8` / `Ctrl+Shift+8` — Snap &amp; Quick-Annotate HUD *(customizable)*
  - `⌘⇧7` / `Ctrl+Shift+7` — Pause / Resume screen capture *(customizable)*

<table>
  <tr>
    <td width="50%">
      <img src="./.github/readme/visuals.png" width="100%" alt="Voxi Screen tab showing annotated screenshots aligned to transcript timestamps and filmstrip" />
      <p align="center"><sub><strong>Screen Tab &amp; Annotations</strong> — key slides synced to playback + collapsible filmstrip</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/settings.png" width="100%" alt="Voxi Universal GGUF Speech Engine settings with 15 curated models, filters, and idle RAM auto-unload" />
      <p align="center"><sub><strong>Built-in Universal GGUF Engine</strong> — 15 curated models, custom .gguf, and RAM auto-unload</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="./.github/readme/ask.png" width="100%" alt="Ask Voxi 2.0 cross-call Q&amp;A with scopes, date filters, and clickable timestamp citations" />
      <p align="center"><sub><strong>Ask Voxi 2.0 &amp; Batch AI</strong> — multi-call memory with scopes, date ranges, and clickable citations</sub></p>
    </td>
    <td width="50%">
      <img src="./.github/readme/recording.png" width="100%" alt="Voxi dual-track live recording view with quick screenshot and annotation controls" />
      <p align="center"><sub><strong>Live Call Capture</strong> — dual waveforms, live transcript, and instant snap/annotate bar</sub></p>
    </td>
  </tr>
</table>

## Install

Download the installer for your OS from [Releases](https://github.com/perlyer/voxi/releases/latest) (**zero terminal setup needed on any OS — the Universal GGUF speech engine is built right into Voxi**):

| Platform | Package | Speech Engines |
|---|---|---|
| **macOS 15.0+** (Apple Silicon) | `.dmg` | Built-in **Universal GGUF** (Apple Metal) + optional `sherpa-onnx` / `whisper-cpp` |
| **Windows** (x64) | `.exe` / `.msi` | Built-in **Universal GGUF** + 1-click `whisper.cpp` (CPU/CUDA) &amp; `sherpa-onnx` |
| **Linux** (x64) | `.AppImage` | Built-in **Universal GGUF** + 1-click `sherpa-onnx` &amp; optional `whisper-server` |

<a name="macos"></a>
### macOS 15.0+ (Apple Silicon)
1. Open the `.dmg`, drag **Voxi.app** to **Applications**, and on first launch (ad-hoc signed open-source build) either click **System Settings → Privacy &amp; Security → Open Anyway** or run:
   ```bash
   xattr -dr com.apple.quarantine /Applications/Voxi.app
   ```
2. Complete the 5-step onboarding wizard: grant **Microphone** and **Screen &amp; System Audio Recording** permissions, pick your microphone, download a GGUF speech model (e.g. **Parakeet TDT v3** or **GigaAM v4**), and optionally configure screen capture.
   *(Optional: `brew install llama.cpp` if you want the managed local LLM runner; on macOS 26+, on-device **Apple Intelligence** works out of the box.)*

<a name="windows"></a>
### Windows
1. Run the installer from [Releases](https://github.com/perlyer/voxi/releases/latest) (if SmartScreen appears for an unsigned build, click **More info → Run anyway**).
2. Download a speech model in the onboarding wizard or **Settings → Speech &amp; Whisper** — the Universal GGUF engine works out of the box. *(Requires [VC++ Redistributable 2015–2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) and a CPU with AVX.)*

<a name="linux"></a>
### Linux
1. Run the `.AppImage` from [Releases](https://github.com/perlyer/voxi/releases/latest) and download a GGUF speech model directly in **Settings**.
2. Voxi captures your default microphone and PipeWire/PulseAudio default sink `.monitor`. For automatic screenshots on Linux, keep `grim` (Wayland) or `gnome-screenshot` / `spectacle` / `scrot` (X11) installed.

## Speech Models

| Model | Engine | Size | Best For |
|---|---|---|---|
| **Parakeet TDT 0.6B v3** | Built-in GGUF | 705 MB | Fast multilingual accuracy (25 languages incl. RU &amp; EN) |
| **Parakeet Ultra** | Built-in GGUF | 705 MB | Higher-accuracy Parakeet 0.6B (25 languages) |
| **GigaAM v4 RNN-T** | Built-in GGUF | 243 MB | Latest Sber GigaAM v4 for Russian &amp; English |
| **GigaAM v3 E2E RNN-T** | Built-in GGUF / ONNX | ~230 MB | Top-tier Russian speech recognition + punctuation |
| **Qwen3-ASR 0.6B / 1.7B** | Built-in GGUF | 811 MB / 1.8 GB | Strong multilingual models (30 languages) |
| **Canary 1B v2** | Built-in GGUF | 1,032 MB | High-accuracy NVIDIA multilingual ASR (25 languages) |
| **Whisper Large v3 Turbo** | Built-in GGUF / `whisper.cpp` | 845 MB / 574 MB | 99 languages with Metal / CUDA acceleration |
| **Cohere Transcribe 2 / Nano** | Built-in GGUF | 1.9 GB / 620 MB | Long-form accuracy across 14–16 languages |
| **SenseVoice Small / Moonshine Base** | Built-in GGUF | 253 MB / 159 MB | Lightweight CJK/multilingual &amp; fast English |
| **Custom `.gguf`** | Built-in GGUF | Any | Load any compatible local GGUF ASR model |

All downloadable speech and managed local LLM GGUF models are verified against pinned **SHA-256** checksums.

## FAQ

- **Does Voxi join my Zoom, Meet, or Teams call as a bot?**  
  No. Voxi captures local microphone and system audio at the OS level (`ScreenCaptureKit`, `WASAPI loopback`, `PipeWire`), so it works silently with any meeting app, Discord, Telegram, or browser tab without notifying or joining calls.
- **How does smart screen capture avoid eating RAM and disk space?**  
  Voxi never records a full video stream during calls. It samples at most 0.5–1 frame per second, runs an in-memory 58 KB visual diff + revisit deduplication so static windows aren't stored twice, and after post-call transcription keeps key aligned screenshots while downscaling unused context frames into lightweight filmstrip thumbnails (auto-pruned after retention).
- **How are passwords and private windows protected during screen capture?**  
  Screen capture is opt-in (`Off` by default), ignores Voxi itself, pauses in 1 click or via `⌘⇧7`, automatically skips password managers (`1Password`, `Bitwarden`, `KeePassXC`), banking/private browser windows (`Incognito`, `InPrivate`, `Private Browsing`), and lets you bake destructive solid/pixelated redaction boxes directly onto saved images.
- **Can Voxi run 100% offline without cloud API keys?**  
  Yes. Transcription (built-in Universal GGUF engine — Parakeet v3, GigaAM v4, Qwen3-ASR, Whisper Turbo — plus legacy `whisper.cpp` and `sherpa-onnx`), visual OCR (`Apple Vision` / `Tesseract`), full-text search (SQLite FTS5), and AI summaries (Apple Intelligence on macOS 26+, built-in `llama-server`, Ollama, or LM Studio) all run locally on your machine.
- **How does Obsidian export work?**  
  Voxi exports structured Markdown notes with summaries, action items, speaker transcripts, `[MM:SS]` timestamps, embedded annotated call screenshots, and entity links directly into your Obsidian vault.
- **Why do macOS or Windows show a security prompt on first launch?**  
  Open-source releases use ad-hoc signing instead of paid Apple Developer ID / EV certificates. Every release includes `.sha256` checksums for verification.

## Development

Prerequisites: Rust `1.80+`, Node.js `20+`, and on Ubuntu/Debian:
```bash
sudo apt-get install -y cmake libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libpulse-dev pkg-config libssl-dev libasound2-dev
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
swift test --package-path native/macos-capture  # macOS

npm --prefix apps/desktop run tauri dev
```

## License

Source code is licensed under the [MIT License](./LICENSE).
