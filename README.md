<div align="center">

# WhisperLite

**Ultra-light, pure-Rust desktop voice dictation — engineered for <= 25 MB idle and <= 150 MB active RAM.**

No Electron. No WebView2. No Python or Docker runtime. Just press a hotkey, speak, and paste anywhere.

[![CI](https://github.com/aarush-ships/wisper-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/aarush-ships/wisper-rs/actions/workflows/ci.yml)
[![Windows Build](https://github.com/aarush-ships/wisper-rs/actions/workflows/build-windows-exe.yml/badge.svg)](https://github.com/aarush-ships/wisper-rs/actions/workflows/build-windows-exe.yml)
[![Release](https://github.com/aarush-ships/wisper-rs/actions/workflows/release.yml/badge.svg)](https://github.com/aarush-ships/wisper-rs/actions/workflows/release.yml)
[![Latest Release](https://img.shields.io/github/v/release/aarush-ships/wisper-rs?label=release)](https://github.com/aarush-ships/wisper-rs/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/aarush-ships/wisper-rs/total?label=downloads)](https://github.com/aarush-ships/wisper-rs/releases)

![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-2563eb)
![RAM Target](https://img.shields.io/badge/RAM-%E2%89%A4%20150%20MB%20active-16a34a)
![Rust](https://img.shields.io/badge/built%20with-Rust%202021-f97316?logo=rust&logoColor=white)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<br>

**[Downloads](#downloads)** · **[Quick Start](#quick-start)** · **[Screenshots](#screenshots)** · **[Features](#features)** · **[How It Works](#how-it-works)** · **[Architecture](#architecture)** · **[Build & CI](#build--ci)** · **[FAQ](#faq--known-limitations)**

</div>

---

## Downloads

> **Pinned release:** [`v0.1.0`](https://github.com/aarush-ships/wisper-rs/releases/tag/v0.1.0) · **[Always grab the latest release →](https://github.com/aarush-ships/wisper-rs/releases/latest)**

All desktop release builds include bundled **`local-whisper` (whisper.cpp)** support and pass automated `--smoke-test` verification in GitHub Actions.

| Platform | Package | Download (Pinned `v0.1.0`) | Status & Notes |
| --- | --- | --- | --- |
| **Windows (x64)** | `.exe` (portable) | [whisper-lite-windows-x64.exe](https://github.com/aarush-ships/wisper-rs/releases/download/v0.1.0/whisper-lite-windows-x64.exe) | Primary target — tray icon, Credential Manager, live RAM readout, `WS_EX_NOACTIVATE` floating pill |
| **macOS (Apple Silicon)** | `.dmg` (`.app` bundle) | *Queued on CI* ([status](https://github.com/aarush-ships/wisper-rs/actions/workflows/release.yml)) | Unsigned `.app` bundle (`macos-15` + `llvm@18`, `Cmd+V` auto-paste); attaches automatically once macOS runner completes |
| **Linux (x86_64)** | `.tar.gz` | [whisper-lite-linux-x86_64.tar.gz](https://github.com/aarush-ships/wisper-rs/releases/download/v0.1.0/whisper-lite-linux-x86_64.tar.gz) | Window-mode build (needs GTK 3 / ALSA / X11 runtime libs) |
| **Android** | `.apk` | *Not available* | Desktop-only architecture ([why?](#faq--known-limitations)) |
| **Integrity Checksums** | `SHA256SUMS.txt` | [SHA256SUMS.txt](https://github.com/aarush-ships/wisper-rs/releases/download/v0.1.0/SHA256SUMS.txt) | Verify downloads with `sha256sum -c` or `Get-FileHash` |

<details>
<summary><b>Verify a Windows download (PowerShell)</b></summary>

```powershell
# 1. Smoke-test the downloaded executable (no mic or API key required)
.\whisper-lite-windows-x64.exe --smoke-test
# Expected output: whisper-lite smoke-test PASS | model=ggml-tiny.en-q5_1 | ...

# 2. Verify SHA-256 checksum against SHA256SUMS.txt
Get-FileHash .\whisper-lite-windows-x64.exe -Algorithm SHA256
```

</details>

<details>
<summary><b>Open an unsigned macOS `.dmg` or Linux `.tar.gz`</b></summary>

- **macOS:** Drag `WhisperLite.app` to **Applications**, then right-click → **Open** the first time (because the release binary isn't Apple-notarized). Grant **Microphone** and **Accessibility** permissions when prompted for global hotkeys and auto-paste.
- **Linux:**
  ```bash
  tar -xzf whisper-lite-linux-x86_64.tar.gz
  cd whisper-lite-linux-x86_64
  ./whisper-lite --smoke-test
  ./whisper-lite
  ```

</details>

---

## Quick Start

1. **Download** the right package from [Downloads](#downloads) and launch **WhisperLite**.
2. **Complete the 6-step Setup Walkthrough:**
   - Pick **Local Ultra-Light** (offline, free, quantized Whisper Q5_1) *or* **BYOK Cloud API** (uses your own key, <= 35 MB RAM).
   - Set your **global hotkey** (default: `Ctrl+Space`, Hold to Talk or Tap to Toggle).
   - Optionally enable **AI Cleanup & Assistant** (punctuation, concise messages, emails, or code formatting).
   - Add custom words/acronyms and test your transform in the sandbox.
3. **Dictate anywhere:** Hold `Ctrl+Space` (or tap in toggle mode), speak, and release. WhisperLite trims silence, transcribes, applies your dictionary & snippets, pastes at your cursor, and restores your previous clipboard.

### Which mode should I pick?

| Mode | Active RAM | Internet Needed? | Best For |
| --- | --- | --- | --- |
| **Local Ultra-Light** (Whisper Q5_1) | ~110–142 MB | Only once to download model | Offline dictation, privacy, zero API cost |
| **BYOK Cloud API** | <= 35 MB | Yes | Older 4 GB laptops, highest accuracy, fast turnaround |

---

## Screenshots

| Setup Walkthrough (Light) | Dictate Tab (Light) |
| :---: | :---: |
| ![WhisperLite 6-step setup walkthrough](docs/screenshots/setup-walkthrough.png) | ![WhisperLite Dictate tab in Gallery Stone light theme](docs/screenshots/dictate-light.png) |

| Models & BYOK Providers (Light) | Dictionary & Snippets (Light) |
| :---: | :---: |
| ![WhisperLite Models and BYOK provider dropdowns](docs/screenshots/models-byok.png) | ![WhisperLite Custom Dictionary and Dynamic Snippets](docs/screenshots/dictionary-snippets.png) |

| Settings (Midnight Slate Dark) |
| :---: |
| ![WhisperLite Settings tab in Midnight Slate dark theme](docs/screenshots/settings-dark.png) |

> *Captured from a live Linux debug build (`default` features). On Windows release builds, live Working Set RAM telemetry, the system tray, Credential Manager storage, and bundled local Whisper are active.*

---

## Features

- **Featherweight Native UI (`eframe`/`egui` + `glow`):** Dual built-in themes — **Gallery Stone** (light) and **Midnight Slate** (dark) — with zero external image assets.
- **Smart RAM Guard (Windows):** Reads live Working Set via `K32GetProcessMemoryInfo` and free physical RAM via `GlobalMemoryStatusEx`. Refuses to load a model without `128 MB` OS headroom and unloads local weights after `idle_unload_secs` (60 s default).
- **Offline Quantized Whisper Models (`local-whisper`):** Resumable HTTPS downloads (`Range` + `ETag`) with a 2-thread CPU cap:

  | Model ID | Description | Disk | Est. Peak RAM |
  | --- | --- | --- | --- |
  | `ggml-tiny.en-q5_1` | Whisper Tiny English (Q5_1) | ~31 MB | ~110 MB |
  | `ggml-tiny-q5_1` | Whisper Tiny Multilingual (Q5_1) | ~32 MB | ~115 MB |
  | `ggml-base.en-q5_1` | Whisper Base English (Q5_1) | ~57 MB | ~142 MB |

- **BYOK Cloud Speech-to-Text (`<= 35 MB` RAM):**
  - **Groq** (`whisper-large-v3-turbo`, `whisper-large-v3`)
  - **OpenAI** (`gpt-4o-mini-transcribe`, `gpt-4o-transcribe`, `whisper-1`)
  - **Deepgram** (`nova-3`, `nova-2`)
  - **Sarvam AI** (`saaras:v3`, `saarika:v2.5`)
  - **ElevenLabs** (`scribe_v1`)
  - **Custom OpenAI-compatible endpoint** (HTTPS enforced; HTTP allowed only for loopback)
- **Optional AI Cleanup & Output Styles:**
  - Providers: **Groq**, **Google Gemini**, **OpenAI**, **Anthropic Claude**, or **Custom OpenAI-compatible**.
  - Styles: `Raw`, `Clean & Punctuate`, `Concise Message`, `Structured Email`, `Code & Technical Terms`.
- **Custom Dictionary & Dynamic Snippets:** Unicode-safe case-insensitive replacements plus `{{date}}`, `{{time}}`, `{{weekday}}`, and `{{clipboard}}`.
- **Floating Dictation Pill & System Tray:** Non-activating bottom-center overlay (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` on Windows) with live RMS waveform, elapsed timer, Cancel, and Done. Zero-CPU blocking event threads for hotkeys and tray actions.
- **Zero-Lost-Text History:** Stores the last 100 dictations (raw + cleaned text, engine label, paste status) in session memory with one-click **Copy** and **Paste (1.5s)** retry.
- **Security by Default:**
  - API keys live in the OS keyring (`windows-native` DPAPI on Windows) — never written to `config.toml`, logs, or clipboard.
  - Custom endpoints require `https://` (plain `http://` only for exact `localhost`, `127.0.0.1`, or `[::1]`).
  - API HTTP requests disable redirects (`.redirects(0)`) and redact secret tokens from error messages.

---

## How It Works

```mermaid
flowchart LR
    A["Global Hotkey (Ctrl+Space)"] --> B["cpal Mic Capture (<= 60s, 16 kHz mono)"]
    B --> C["Energy VAD Silence Trim"]
    C --> D{"Engine Mode"}
    D -->|Local| E["whisper.cpp Q5_1 (2 threads, idle unload)"]
    D -->|BYOK Cloud| F["HTTPS STT API (Groq / OpenAI / Deepgram / ...)"]
    E --> G["Dictionary & Snippets"]
    F --> G
    G --> H{"AI Cleanup?"}
    H -->|Yes| I["BYOK LLM Rewrite"]
    H -->|No| J["Auto-Paste + Restore Clipboard"]
    I --> J
    J --> K["Session History (Zero Lost Text)"]
```

---

## Architecture

| Module | What It Does |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Entry point, `--smoke-test` self-check, `eframe` window setup |
| [`src/ui.rs`](src/ui.rs) | 6-step setup walkthrough, 5-tab main window, floating dictation pill |
| [`src/theme.rs`](src/theme.rs) | Gallery Stone (light) and Midnight Slate (dark) design tokens |
| [`src/audio.rs`](src/audio.rs) | `cpal` mic capture, 16 kHz mono resampler, RMS meter, PCM16 WAV encoder |
| [`src/pipeline.rs`](src/pipeline.rs) | Energy VAD trimmer, Unicode-safe dictionary & snippets, history ring buffer |
| [`src/transcribe.rs`](src/transcribe.rs) | Resumable model downloader, `whisper-rs` wrapper, BYOK HTTP clients |
| [`src/providers.rs`](src/providers.rs) | Curated model/provider catalogs, URL validation, OS keyring helpers |
| [`src/paste.rs`](src/paste.rs) | Global hotkeys, clipboard-restoring paste (`Ctrl+V` / `Cmd+V`), tray & pill helpers |
| [`src/memory.rs`](src/memory.rs) | Windows Working Set / physical RAM telemetry and load-time RAM guard |
| [`src/config.rs`](src/config.rs) | Atomic single-file TOML config (zero secrets stored) |

---

## Build & CI

All builds run automatically on **GitHub Actions**, so low-RAM laptops never need to compile Rust, LLVM, or `whisper.cpp` locally:

| Workflow | Trigger | Runner | Purpose |
| --- | --- | --- | --- |
| [`ci.yml`](.github/workflows/ci.yml) | Push / PR to `main` | `ubuntu-latest` | `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo build`, `--smoke-test` |
| [`build-windows-exe.yml`](.github/workflows/build-windows-exe.yml) | Push / PR / Manual | `windows-latest` | Clippy + tests (default & `local-whisper`), stripped `whisper-lite.exe`, smoke test, uploads `whisper-lite-windows-x64` artifact (30-day retention) |
| [`release.yml`](.github/workflows/release.yml) | Tag `v*` / Manual | Windows, macOS, Linux | Builds `.exe`, `.dmg`, and `.tar.gz` with `local-whisper`, smoke-tests each, generates `SHA256SUMS.txt`, and publishes a GitHub Release |

<details>
<summary><b>Build from source locally (Windows & Linux)</b></summary>

### Windows (PowerShell)
```powershell
# Default build (BYOK cloud mode — fast, no LLVM/CMake needed)
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --smoke-test
cargo run
```
To bundle `whisper.cpp` locally, install CMake and LLVM/Clang 18, set `LIBCLANG_PATH` to LLVM's `bin` folder, and pass `--features local-whisper`.

### Linux (Ubuntu / Debian)
```bash
sudo apt-get install -y libglib2.0-dev libgtk-3-dev libasound2-dev \
  libayatana-appindicator3-dev libxdo-dev libxkbcommon-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --smoke-test
cargo run
```
Add `cmake` and `libclang-dev` and pass `--features local-whisper` to enable local Whisper inference.

</details>

---

## FAQ & Known Limitations

- **Why is there no Android `.apk`?**
  WhisperLite is built specifically for desktop operating systems using `eframe` (desktop OpenGL windowing), `global-hotkey`, `tray-icon`, `arboard`, and `enigo` keyboard injection. Android does not expose desktop global hotkeys or synthetic `Ctrl+V` injection — supporting mobile would require a separate Android IME / NDK project.
- **Where are my API keys stored?**
  On Windows, strictly inside **Windows Credential Manager** (`keyring` `windows-native` DPAPI) — never in `config.toml`, logs, or clipboard. macOS Keychain (`apple-native`) and Linux Secret Service backends are not enabled yet.
- **Is dictation history saved to disk?**
  No — the 100-item Zero-Lost-Text history ring buffer lives in memory for the current session only and resets when you quit.
- **Can I enter a custom model name for a Custom OpenAI-compatible endpoint?**
  The UI dropdown lists curated defaults. To use another model ID, edit `stt_model_id` or `assistant_model_id` in `config.toml`.
- **Where is `config.toml` stored?**
  Under `%APPDATA%\whisper-lite\config.toml` on Windows, `$XDG_CONFIG_HOME/whisper-lite/config.toml` on Linux/macOS (falling back to `./whisper-lite/config.toml` if unset).
- **Windows vs Linux/macOS parity:**
  Live OS RAM telemetry (`K32GetProcessMemoryInfo` / `GlobalMemoryStatusEx`), `WS_EX_NOACTIVATE` non-activating pill flags, and the Windows Credential Manager backend are Windows-specific. On Linux, the system tray is disabled gracefully to avoid a GTK event-loop conflict.

---

## License

Released under the [MIT License](LICENSE).
