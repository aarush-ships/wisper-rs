# WhisperLite

[![CI](https://github.com/aarush-ships/wisper-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/aarush-ships/wisper-rs/actions/workflows/ci.yml)
[![Build Windows EXE](https://github.com/aarush-ships/wisper-rs/actions/workflows/build-windows-exe.yml/badge.svg)](https://github.com/aarush-ships/wisper-rs/actions/workflows/build-windows-exe.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Ultra-light (**<= 25 MB idle / <= 150 MB active RAM** target), pure-Rust voice dictation desktop app for Windows built with `eframe`/`egui` + `glow` — zero Electron, zero WebView2, and zero Python or Docker runtime.

It combines an OpenWhispr-style 6-step setup walkthrough and BYOK provider dropdowns, Handy-style global hotkey + clipboard-restoring auto-paste, and Sayso-style Zero-Lost-Text session history.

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

> **Note:** Screenshots were captured from a live Linux X11 debug build (`default` features without `local-whisper`), so the RAM readout shows `n/a`, the local engine shows `not bundled in build`, and the status bar shows the Linux window-mode fallback for the tray icon. On Windows builds from CI, live Working Set telemetry, the Windows system tray, Credential Manager storage, and local quantized Whisper inference are enabled.

---

## Highlights

- **Native Rust UI (`eframe`/`egui` + `glow`):** Dual built-in themes — **Gallery Stone** (default light) and **Midnight Slate** (dark), zero external image assets.
- **Real RAM Readout & Idle Guard (Windows):** Reads live Working Set via `K32GetProcessMemoryInfo` and available physical RAM via `GlobalMemoryStatusEx`. Blocks local model loads without OS headroom (`128 MB` safety margin) and unloads weights automatically after `idle_unload_secs` (60 s default).
- **Local Quantized Models (`local-whisper` feature):** Resumable HTTPS downloads with ETag/`Range` support, 2-thread CPU cap, and lazy load / idle unload:
  | Model ID | Description | Disk | Est. Peak RAM |
  | --- | --- | --- | --- |
  | `ggml-tiny.en-q5_1` | Whisper Tiny EN (Q5_1) | ~31 MB | ~110 MB |
  | `ggml-tiny-q5_1` | Whisper Tiny Multilingual (Q5_1) | ~32 MB | ~115 MB |
  | `ggml-base.en-q5_1` | Whisper Base EN (Q5_1) | ~57 MB | ~142 MB |
- **Pure-Rust Audio Pipeline:** `cpal` capture capped at 60 s (`3.66 MiB` max f32 buffer), incremental phase-preserving 16 kHz mono resampler, RMS energy VAD silence trimmer (20 ms frames, 60 ms padding), and 44-byte PCM16 WAV encoder.
- **BYOK Cloud Dropdowns (`<= 35 MB` active RAM mode):**
  - **Speech-to-Text:** Groq (`whisper-large-v3-turbo`, `whisper-large-v3`), OpenAI (`gpt-4o-mini-transcribe`, `gpt-4o-transcribe`, `whisper-1`), Deepgram (`nova-3`, `nova-2`), Sarvam AI (`saaras:v3`, `saarika:v2.5`), ElevenLabs (`scribe_v1`), Custom OpenAI-compatible endpoint.
  - **AI Assistant & Cleanup:** Groq (`llama-3.3-70b-versatile`, `llama-3.1-8b-instant`), Google Gemini (`gemini-2.5-flash`, `gemini-2.5-flash-lite`), OpenAI (`gpt-4o-mini`, `gpt-4.1-mini`), Anthropic Claude (`claude-3-5-haiku-latest`, `claude-sonnet-4-20250514`), Custom OpenAI-compatible endpoint.
  - **Output Styles:** Raw (No AI Edit), Clean & Punctuate, Concise Message, Structured Email, Code & Technical Terms.
- **Custom Dictionary & Dynamic Snippets:** Unicode-safe case-insensitive phrase replacements plus `{{date}}`, `{{time}}`, `{{weekday}}`, and `{{clipboard}}` placeholders.
- **Floating Dictation Pill & System Tray:** Non-activating bottom-center overlay on the active monitor (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW` on Windows) with live RMS waveform, elapsed timer, Cancel, and Done. Zero-CPU blocking event threads for global hotkeys and tray menu actions.
- **Zero-Lost-Text Session History:** Keeps the last 100 transcripts (raw + cleaned text, engine label, paste status) in memory with one-click Copy and delayed `Paste (1.5s)` retry.
- **Security by Default:**
  - API keys live strictly in the OS keyring (`keyring` with `windows-native` DPAPI on Windows) — never written to `config.toml`, logs, or clipboard.
  - Custom endpoints enforce `https://` (plain `http://` is permitted only for exact loopback hosts: `localhost`, `127.0.0.1`, `[::1]`).
  - API HTTP requests disable redirects (`.redirects(0)`) and redact secret values from error summaries.

---

## Architecture

| Module | Responsibility |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Entry point, `--smoke-test` self-check, `eframe` window bootstrap |
| [`src/ui.rs`](src/ui.rs) | 6-step setup walkthrough, 5-tab main window, floating dictation pill |
| [`src/theme.rs`](src/theme.rs) | Gallery Stone (light) and Midnight Slate (dark) design tokens |
| [`src/audio.rs`](src/audio.rs) | `cpal` mic capture, 16 kHz mono resampler, RMS meter, PCM16 WAV encoder |
| [`src/pipeline.rs`](src/pipeline.rs) | Energy VAD trimmer, Unicode-safe dictionary & snippets, session history ring buffer |
| [`src/transcribe.rs`](src/transcribe.rs) | Resumable model downloader, `whisper-rs` wrapper, BYOK STT & AI HTTP clients |
| [`src/providers.rs`](src/providers.rs) | Curated model/provider catalogs, URL validation, OS keyring helpers |
| [`src/paste.rs`](src/paste.rs) | Global hotkey manager, clipboard-restoring `Ctrl+V` injector, tray & pill helpers |
| [`src/memory.rs`](src/memory.rs) | Windows Working Set / physical RAM telemetry and load-time RAM guard |
| [`src/config.rs`](src/config.rs) | Atomic single-file TOML configuration (zero secrets stored) |

---

## GitHub Actions CI & Windows `.exe` Build

This repository includes two workflows under `.github/workflows/`:

1. **[`ci.yml`](.github/workflows/ci.yml) — Fast Linux CI (`ubuntu-latest`)**
   - Installs Linux GUI/audio dev libraries (`glib`, `gtk-3`, `alsa`, `ayatana-appindicator3`, `libxdo`, `xkbcommon`, `xcb`).
   - Runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --verbose`, `cargo build`, and `./target/debug/whisper-lite --smoke-test`.
2. **[`build-windows-exe.yml`](.github/workflows/build-windows-exe.yml) — Portable Windows `.exe` (`windows-latest`)**
   - Designed so low-RAM laptops never have to compile Rust/LLVM/whisper.cpp locally.
   - Installs CMake and LLVM/Clang 18 (`LIBCLANG_PATH`), runs `cargo clippy --all-targets -- -D warnings` and `cargo test --verbose` (both default and `--features local-whisper`).
   - Builds the stripped release binary (`opt-level = "z"`, LTO, `codegen-units = 1`, `panic = "abort"`), verifies `whisper-lite.exe --smoke-test` exits `0` with `smoke-test PASS`, and uploads the **`whisper-lite-windows-x64`** artifact (30-day retention).
   - Supports manual `workflow_dispatch` with `enable_local_whisper=false` for a cloud-only binary without bundling `whisper.cpp`.

### Verifying a Downloaded Release Binary (Windows)

1. Go to the **Actions** tab → latest **Build Windows EXE (WhisperLite)** run → download **`whisper-lite-windows-x64`**.
2. Run:
   ```powershell
   .\whisper-lite.exe --smoke-test
   ```
   Confirm exit code `0` and `whisper-lite smoke-test PASS` output.
3. Launch `whisper-lite.exe` and verify in Task Manager that Working Set stays `<= 30 MB` idle and `<= 150 MB` active during `ggml-tiny.en-q5_1` dictation.

---

## Local Development

### Windows (PowerShell)

```powershell
# Fast default build (BYOK cloud mode, no LLVM/CMake required)
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --smoke-test
cargo run
```

To build locally with bundled `whisper.cpp` (`local-whisper` feature), install CMake and LLVM/Clang 18, set `LIBCLANG_PATH` to the LLVM `bin` directory, and add `--features local-whisper`.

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

---

## Known Limitations

- **Windows-first platform APIs:** OS memory telemetry (`K32GetProcessMemoryInfo` / `GlobalMemoryStatusEx`), non-activating pill flags (`WS_EX_NOACTIVATE`), system tray integration, and `keyring`'s `windows-native` backend target Windows. On Linux, the app falls back gracefully to window-only mode and reports `RAM n/a`.
- **In-memory history:** The 100-item Zero-Lost-Text history ring buffer lives in memory for the current session only and is cleared on exit.
- **Custom endpoint model IDs:** The UI model selector dropdowns show curated defaults; to use an arbitrary model name with a custom OpenAI-compatible endpoint, set `stt_model_id` or `assistant_model_id` in `config.toml`.
- **Config location on Linux:** `AppConfig::data_dir()` checks `APPDATA`, then `XDG_CONFIG_HOME`, and falls back to `./whisper-lite` if neither is set.

---

## License

[MIT](LICENSE)
