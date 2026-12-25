//! Local quantized Whisper engine (lazy load + idle auto-unload + resumable downloader)
//! and BYOK Cloud STT / AI Assistant HTTP clients (ureq TLS, zero-secret config).

use crate::config::AssistantStyle;
use crate::memory::MemorySnapshot;
use crate::paste::{HotkeySignal, TrayAction};
use crate::providers::{
    endpoint_is_loopback, find_local_model, find_provider, load_api_key, local_model_path,
    resolve_endpoint_url, validate_endpoint_url, ASSISTANT_PROVIDERS, STT_PROVIDERS,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub enum WorkerEvent {
    Hotkey(HotkeySignal),
    Tray(TrayAction),
    ModelDownloaded {
        model_id: String,
        result: Result<PathBuf, String>,
    },
    TranscriptionDone {
        raw_text: String,
        final_text: String,
        engine_label: String,
        ai_note: Option<String>,
        latency_ms: u64,
        error: Option<String>,
    },
    PasteDone {
        history_id: u64,
        result: Result<(), String>,
    },
}

pub struct DownloadState {
    pub model_id: String,
    pub downloaded: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

impl DownloadState {
    pub fn new(model_id: String) -> Self {
        Self {
            model_id,
            downloaded: AtomicU64::new(0),
            total: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
        }
    }

    pub fn progress_fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed);
        if total == 0 {
            return 0.0;
        }
        (self.downloaded.load(Ordering::Relaxed) as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

pub fn build_dictionary_hint(dictionary: &BTreeMap<String, String>) -> String {
    let mut seen = BTreeSet::new();
    let mut hint = String::new();
    for val in dictionary.values() {
        let clean = val.replace('\0', "").trim().to_string();
        if clean.is_empty() || !seen.insert(clean.clone()) {
            continue;
        }
        if !hint.is_empty() {
            if hint.len() + clean.len() + 2 > 200 {
                break;
            }
            hint.push_str(", ");
        }
        hint.push_str(&clean);
    }
    hint
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total_part) = header.split_once('/')?;
    total_part.trim().parse::<u64>().ok()
}

pub fn spawn_model_download(
    model_id: String,
    models_dir: PathBuf,
    state: Arc<DownloadState>,
    tx: Sender<WorkerEvent>,
    wake_ctx: egui::Context,
) {
    thread::spawn(move || {
        let result = download_model_resumable(&model_id, &models_dir, &state);
        let _ = tx.send(WorkerEvent::ModelDownloaded { model_id, result });
        wake_ctx.request_repaint();
    });
}

fn request_model_stream(
    agent: &ureq::Agent,
    url: &str,
    existing: u64,
    etag: Option<&str>,
) -> Result<(ureq::Response, u64), String> {
    let mut req = agent.get(url);
    if existing > 0 {
        req = req.set("Range", &format!("bytes={existing}-"));
        if let Some(tag) = etag {
            req = req.set("If-Range", tag);
        }
    }
    match req.call() {
        Ok(r) => Ok((r, existing)),
        Err(ureq::Error::Status(416, _)) => {
            let fresh = agent
                .get(url)
                .call()
                .map_err(|e| format!("Download retry failed: {}", summarize_ureq_error(e, None)))?;
            Ok((fresh, 0))
        }
        Err(e) => Err(format!(
            "Model download failed: {}",
            summarize_ureq_error(e, None)
        )),
    }
}

fn download_model_resumable(
    model_id: &str,
    models_dir: &Path,
    state: &DownloadState,
) -> Result<PathBuf, String> {
    let spec = find_local_model(model_id);
    let url = validate_endpoint_url(spec.download_url)?;
    if !url.to_ascii_lowercase().starts_with("https://") {
        return Err("Model downloads must use HTTPS.".to_string());
    }
    fs::create_dir_all(models_dir)
        .map_err(|e| format!("Failed to create models dir {}: {e}", models_dir.display()))?;

    let final_path = local_model_path(models_dir, spec.id);
    let part_path = models_dir.join(format!("{}.bin.part", spec.id));
    let etag_path = models_dir.join(format!("{}.bin.etag", spec.id));
    let existing = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    let saved_etag = fs::read_to_string(&etag_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build();

    let (resp, mut start_offset) =
        request_model_stream(&agent, &url, existing, saved_etag.as_deref())?;
    let status = resp.status();
    if (300..400).contains(&status) {
        return Err(format!(
            "Unexpected redirect response (HTTP {status}) during model download."
        ));
    }
    let append = status == 206 && start_offset > 0;
    if !append {
        start_offset = 0;
    }
    if let Some(new_etag) = resp.header("ETag") {
        let _ = fs::write(&etag_path, new_etag.trim());
    }

    let total = if append {
        resp.header("Content-Range")
            .and_then(parse_content_range_total)
            .or_else(|| {
                resp.header("Content-Length")
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(|len| len + start_offset)
            })
            .unwrap_or(0)
    } else {
        resp.header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };
    state.downloaded.store(start_offset, Ordering::Relaxed);
    state.total.store(total, Ordering::Relaxed);

    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&part_path)
        .map_err(|e| format!("Failed to open {}: {e}", part_path.display()))?;

    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut written = start_offset;
    loop {
        if state.cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled (partial file kept for resume).".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download stream error: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {e}"))?;
        written += n as u64;
        state.downloaded.store(written, Ordering::Relaxed);
    }
    file.flush()
        .map_err(|e| format!("Failed to flush model file: {e}"))?;
    drop(file);

    if written < 1024 * 1024 {
        return Err("Downloaded file is unexpectedly small (<1 MB); aborted.".to_string());
    }
    if total == 0 || written != total {
        return Err(format!(
            "Incomplete download ({written} of {total} bytes); click Download to resume."
        ));
    }
    fs::rename(&part_path, &final_path).map_err(|e| {
        format!(
            "Failed to finalize model file {}: {e}",
            final_path.display()
        )
    })?;
    let _ = fs::remove_file(&etag_path);
    Ok(final_path)
}

#[cfg(feature = "local-whisper")]
pub struct LocalWhisperEngine {
    ctx: Option<whisper_rs::WhisperContext>,
    loaded_model_id: Option<String>,
    last_used: Instant,
}

#[cfg(feature = "local-whisper")]
impl LocalWhisperEngine {
    pub fn new() -> Self {
        Self {
            ctx: None,
            loaded_model_id: None,
            last_used: Instant::now(),
        }
    }

    pub fn is_compiled() -> bool {
        true
    }

    pub fn loaded_model_id(&self) -> Option<&str> {
        self.loaded_model_id.as_deref()
    }

    pub fn unload_now(&mut self) -> bool {
        let was_loaded = self.ctx.take().is_some();
        self.loaded_model_id = None;
        was_loaded
    }

    pub fn unload_if_idle(&mut self, idle_unload_secs: u64) -> bool {
        if self.ctx.is_some() && self.last_used.elapsed() >= Duration::from_secs(idle_unload_secs) {
            return self.unload_now();
        }
        false
    }

    pub fn transcribe(
        &mut self,
        samples: &[f32],
        model_id: &str,
        model_path: &Path,
        budget_mb: u32,
        prompt_hint: &str,
        ram_snapshot: Option<MemorySnapshot>,
    ) -> Result<String, String> {
        use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

        if !model_path.exists() {
            return Err(format!(
                "Model '{model_id}' is not downloaded yet. Open Models & BYOK to download it."
            ));
        }
        let spec = find_local_model(model_id);
        let need_reload = self.ctx.is_none() || self.loaded_model_id.as_deref() != Some(spec.id);
        if need_reload {
            self.unload_now();
            crate::memory::check_model_ram_guard(
                spec.id,
                spec.est_peak_ram_mb,
                budget_mb,
                ram_snapshot,
            )?;
            let path_str = model_path
                .to_str()
                .ok_or_else(|| "Model path contains invalid UTF-8.".to_string())?;
            let mut ctx_params = WhisperContextParameters::default();
            ctx_params.use_gpu(false);
            let loaded = WhisperContext::new_with_params(path_str, ctx_params)
                .map_err(|e| format!("Failed to load Whisper model '{}': {e}", spec.id))?;
            self.ctx = Some(loaded);
            self.loaded_model_id = Some(spec.id.to_string());
        }

        let ctx = self
            .ctx
            .as_ref()
            .ok_or_else(|| "Whisper context missing after load.".to_string())?;
        let mut state = ctx
            .create_state()
            .map_err(|e| format!("Failed to allocate Whisper state: {e}"))?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_n_threads(2);
        params.set_no_context(true);
        params.set_suppress_blank(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if spec.id.contains(".en") {
            params.set_language(Some("en"));
        } else {
            params.set_language(None);
        }
        let clean_prompt = prompt_hint.replace('\0', "");
        if !clean_prompt.is_empty() {
            params.set_initial_prompt(&clean_prompt);
        }

        state
            .full(params, samples)
            .map_err(|e| format!("Local Whisper inference failed: {e}"))?;

        let count = state
            .full_n_segments()
            .map_err(|e| format!("Failed to read Whisper segment count: {e}"))?;
        let mut out = String::new();
        for idx in 0..count {
            let seg = state
                .full_get_segment_text_lossy(idx)
                .map_err(|e| format!("Failed to read Whisper segment {idx}: {e}"))?;
            let trimmed = seg.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(trimmed);
            }
        }
        self.last_used = Instant::now();
        Ok(out)
    }
}

#[cfg(not(feature = "local-whisper"))]
pub struct LocalWhisperEngine {
    _unused: Instant,
}

#[cfg(not(feature = "local-whisper"))]
impl LocalWhisperEngine {
    pub fn new() -> Self {
        Self {
            _unused: Instant::now(),
        }
    }

    pub fn is_compiled() -> bool {
        false
    }

    pub fn loaded_model_id(&self) -> Option<&str> {
        None
    }

    pub fn unload_now(&mut self) -> bool {
        false
    }

    pub fn unload_if_idle(&mut self, _idle_unload_secs: u64) -> bool {
        false
    }

    pub fn transcribe(
        &mut self,
        _samples: &[f32],
        _model_id: &str,
        _model_path: &Path,
        _budget_mb: u32,
        _prompt_hint: &str,
        _ram_snapshot: Option<MemorySnapshot>,
    ) -> Result<String, String> {
        Err("Local Whisper engine is not bundled in this build. Use CI default (local-whisper enabled) or switch to BYOK Cloud mode.".to_string())
    }
}

impl Default for LocalWhisperEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn api_agent(timeout_read_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(timeout_read_secs))
        .redirects(0)
        .build()
}

fn redact_secret(text: &str, secret: Option<&str>) -> String {
    match secret.filter(|s| !s.is_empty()) {
        Some(s) => text.replace(s, "[REDACTED]"),
        None => text.to_string(),
    }
}

fn summarize_ureq_error(err: ureq::Error, secret: Option<&str>) -> String {
    let raw = match err {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let brief: String = body.trim().chars().take(200).collect();
            if brief.is_empty() {
                format!("HTTP {code}")
            } else {
                format!("HTTP {code}: {brief}")
            }
        }
        ureq::Error::Transport(t) => format!("Network error: {t}"),
    };
    redact_secret(&raw, secret)
}

fn read_checked_response(resp: ureq::Response, label: &str) -> Result<String, String> {
    let status = resp.status();
    if (300..400).contains(&status) {
        return Err(format!(
            "{label} returned redirect HTTP {status} (blocked to protect API credentials)."
        ));
    }
    resp.into_string()
        .map_err(|e| format!("Failed to read {label} response: {e}"))
}

fn url_encode_query_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for byte in val.bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn build_multipart_wav_body(
    boundary: &str,
    fields: &[(&str, &str)],
    wav_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav_bytes.len() + 512);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: audio/wav\r\n\r\n");
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

pub fn parse_stt_response(provider_id: &str, json_body: &str) -> Result<String, String> {
    let parsed: Value =
        serde_json::from_str(json_body).map_err(|e| format!("Invalid STT JSON response: {e}"))?;
    let text = match provider_id {
        "deepgram" => parsed
            .pointer("/results/channels/0/alternatives/0/transcript")
            .and_then(Value::as_str),
        "sarvam" => parsed.get("transcript").and_then(Value::as_str),
        _ => parsed.get("text").and_then(Value::as_str),
    };
    text.map(|s| s.trim().to_string())
        .ok_or_else(|| format!("STT response missing transcript field for '{provider_id}'."))
}

pub fn parse_assistant_response(provider_id: &str, json_body: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(json_body)
        .map_err(|e| format!("Invalid AI Assistant JSON response: {e}"))?;
    let text = match provider_id {
        "anthropic" => parsed.pointer("/content/0/text").and_then(Value::as_str),
        _ => parsed
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str),
    };
    text.map(|s| s.trim().to_string())
        .ok_or_else(|| format!("AI Assistant response missing output text for '{provider_id}'."))
}

fn required_key_or_loopback(slot: &str, url: &str, label: &str) -> Result<Option<String>, String> {
    match load_api_key(slot)? {
        Some(k) => Ok(Some(k)),
        None if endpoint_is_loopback(url) => Ok(None),
        None => Err(format!(
            "No API key stored for {label}. Save it in Models & BYOK (OS Credential Manager)."
        )),
    }
}

pub fn transcribe_cloud_stt(
    provider_id: &str,
    model_id: &str,
    custom_url: &str,
    wav_bytes: &[u8],
) -> Result<String, String> {
    let spec = find_provider(STT_PROVIDERS, provider_id);
    let url = resolve_endpoint_url(spec, custom_url)?;
    let key = required_key_or_loopback(&format!("stt:{}", spec.id), &url, spec.label)?;
    let agent = api_agent(45);

    let resp = if spec.id == "deepgram" {
        let dg_url = format!(
            "{url}?model={}&smart_format=true",
            url_encode_query_value(model_id)
        );
        let mut req = agent.post(&dg_url).set("Content-Type", "audio/wav");
        if let Some(ref k) = key {
            req = req.set("Authorization", &format!("Token {k}"));
        }
        req.send_bytes(wav_bytes)
    } else {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let boundary = format!("----WhisperLite{nanos:x}");
        let model_field = if spec.id == "elevenlabs" {
            "model_id"
        } else {
            "model"
        };
        let body = build_multipart_wav_body(&boundary, &[(model_field, model_id)], wav_bytes);
        let mut req = agent.post(&url).set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        );
        if let Some(ref k) = key {
            req = match spec.id {
                "sarvam" => req.set("api-subscription-key", k),
                "elevenlabs" => req.set("xi-api-key", k),
                _ => req.set("Authorization", &format!("Bearer {k}")),
            };
        }
        req.send_bytes(&body)
    };

    let response = resp.map_err(|e| {
        format!(
            "{} STT failed: {}",
            spec.label,
            summarize_ureq_error(e, key.as_deref())
        )
    })?;
    let raw = read_checked_response(response, spec.label)?;
    parse_stt_response(spec.id, &raw)
}

pub fn run_assistant_cleanup(
    provider_id: &str,
    model_id: &str,
    custom_url: &str,
    style: AssistantStyle,
    text: &str,
) -> Result<String, String> {
    if style == AssistantStyle::Raw || text.trim().is_empty() {
        return Ok(text.to_string());
    }
    let spec = find_provider(ASSISTANT_PROVIDERS, provider_id);
    let url = resolve_endpoint_url(spec, custom_url)?;
    let key = required_key_or_loopback(&format!("assistant:{}", spec.id), &url, spec.label)?;
    let system_prompt = style.system_prompt();
    let agent = api_agent(30);

    let (mut req, payload) = if spec.id == "anthropic" {
        let mut r = agent.post(&url).set("anthropic-version", "2023-06-01");
        if let Some(ref k) = key {
            r = r.set("x-api-key", k);
        }
        let body = json!({
            "model": model_id,
            "max_tokens": 1024,
            "system": system_prompt,
            "messages": [{ "role": "user", "content": text }],
        });
        (r, body)
    } else {
        let mut r = agent.post(&url);
        if let Some(ref k) = key {
            r = r.set("Authorization", &format!("Bearer {k}"));
        }
        let body = json!({
            "model": model_id,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": text }
            ],
        });
        (r, body)
    };

    req = req.set("Content-Type", "application/json");
    let response = req.send_json(payload).map_err(|e| {
        format!(
            "{} cleanup failed: {}",
            spec.label,
            summarize_ureq_error(e, key.as_deref())
        )
    })?;
    let raw = read_checked_response(response, spec.label)?;
    parse_assistant_response(spec.id, &raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_body_contains_boundary_fields_and_wav_bytes() {
        let wav = [1_u8, 2, 3, 4];
        let body = build_multipart_wav_body("BOUND", &[("model", "whisper-large-v3")], &wav);
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--BOUND\r\n"));
        assert!(text.contains("name=\"model\"\r\n\r\nwhisper-large-v3\r\n"));
        assert!(text.contains("filename=\"audio.wav\""));
        assert!(text.contains("Content-Type: audio/wav\r\n\r\n"));
        assert!(text.ends_with("--BOUND--\r\n"));
    }

    #[test]
    fn parse_stt_response_handles_all_provider_shapes() {
        assert_eq!(
            parse_stt_response("groq", r#"{"text":" hello world "}"#).unwrap(),
            "hello world"
        );
        assert_eq!(
            parse_stt_response("sarvam", r#"{"transcript":"namaste"}"#).unwrap(),
            "namaste"
        );
        assert_eq!(
            parse_stt_response(
                "deepgram",
                r#"{"results":{"channels":[{"alternatives":[{"transcript":"nova output"}]}]}}"#
            )
            .unwrap(),
            "nova output"
        );
        assert!(parse_stt_response("openai", r#"{"error":"bad"}"#).is_err());
    }

    #[test]
    fn parse_assistant_response_handles_openai_and_anthropic() {
        assert_eq!(
            parse_assistant_response(
                "openai",
                r#"{"choices":[{"message":{"content":"Clean sentence."}}]}"#
            )
            .unwrap(),
            "Clean sentence."
        );
        assert_eq!(
            parse_assistant_response("anthropic", r#"{"content":[{"text":"Polished."}]}"#).unwrap(),
            "Polished."
        );
        assert!(parse_assistant_response("anthropic", r#"{}"#).is_err());
    }

    #[test]
    fn dictionary_hint_strips_nul_deduplicates_and_keeps_prefixes() {
        let mut dict = BTreeMap::new();
        dict.insert("a".to_string(), "GitHub".to_string());
        dict.insert("b".to_string(), "Git\0Hub".to_string());
        dict.insert("c".to_string(), "Git".to_string());
        assert_eq!(build_dictionary_hint(&dict), "GitHub, Git");
    }

    #[test]
    fn redact_secret_masks_leaked_key() {
        let out = redact_secret("bad token sk-secret-123 echoed", Some("sk-secret-123"));
        assert!(!out.contains("sk-secret-123"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn content_range_and_url_encoding_work_cleanly() {
        assert_eq!(parse_content_range_total("bytes 10-99/1000"), Some(1000));
        assert_eq!(parse_content_range_total("invalid"), None);
        assert_eq!(url_encode_query_value("saaras:v3"), "saaras%3Av3");
    }
}
