# WhisperLite

Ultra-light (**<= 25 MB idle / <= 150 MB active RAM**), pure-Rust voice dictation desktop app for Windows with an OpenWhispr-style 6-step walkthrough and BYOK dropdowns, Handy-style global hotkey + clipboard-restoring auto-paste, and Sayso-style Zero-Lost-Text history.

## Highlights
- **Native Rust UI (`eframe`/`egui` + `glow`):** Zero Electron, zero WebView2, zero Python/Docker runtime.
- **Real RAM Readout & Idle Guard:** Reads live Windows Working Set via `K32GetProcessMemoryInfo` and available physical RAM via `GlobalMemoryStatusEx`, blocks model loads without headroom, and unloads local weights after `idle_unload_secs` (60s default).
- **Local Quantized Models (`local-whisper` feature):** `ggml-tiny.en-q5_1` (~31 MB disk), `ggml-tiny-q5_1` (~32 MB disk), `ggml-base.en-q5_1` (~57 MB disk) with resumable HTTPS download and 2-thread CPU cap.
- **OpenWhispr-Parity BYOK Dropdowns:**
  - STT: Groq, OpenAI, Deepgram, Sarvam AI, ElevenLabs, Custom OpenAI-compatible endpoint.
  - AI Assistant: Groq, Google Gemini, OpenAI, Anthropic Claude, Custom OpenAI-compatible endpoint.
  - Output Styles: Raw, Clean & Punctuate, Concise Message, Structured Email, Code & Technical Terms.
- **Custom Dictionary & Dynamic Snippets:** Unicode-safe case-insensitive replacements plus `{{date}}`, `{{time}}`, `{{weekday}}`, and `{{clipboard}}`.
- **Non-Activating Floating Dictation Pill & System Tray:** Bottom-center overlay on the active monitor (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`) with live RMS waveform, elapsed timer, Cancel, and Done.
- **Security:** API keys live strictly in Windows Credential Manager (`keyring` with `windows-native` feature) — never in `config.toml`, logs, or clipboard. Custom endpoints enforce HTTPS (except exact `localhost`, `127.0.0.1`, `[::1]` loopback).

## Cloud Windows `.exe` Build (GitHub Actions)
This repository is designed to compile on GitHub Actions (`windows-latest`), keeping 4 GB RAM laptops free of heavy Rust/LLVM builds:

1. Push to `https://github.com/aarush-ships/whisper-lite`.
2. `.github/workflows/build-windows-exe.yml` installs CMake + LLVM/libclang, runs `cargo clippy -- -D warnings`, runs `cargo test` (default and `local-whisper`), builds the stripped `whisper-lite.exe`, verifies `--smoke-test`, and uploads the `whisper-lite-windows-x64` artifact.
3. Download `whisper-lite.exe` and verify:
   - `.\whisper-lite.exe --smoke-test` exits `0`.
   - Task Manager Working Set stays <= 30 MB idle and <= 150 MB active during `ggml-tiny.en-q5_1` dictation.

## License
MIT
