//! OpenWhispr-parity Local Model Registry & BYOK Provider Dropdown Catalog.
//! API keys are stored via OS Credential Manager (Windows DPAPI via keyring windows-native).

use std::path::Path;

pub struct LocalModelSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub disk_mb: u32,
    #[cfg_attr(not(feature = "local-whisper"), allow(dead_code))]
    pub est_peak_ram_mb: u32,
    pub download_url: &'static str,
}

pub struct ProviderSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub default_models: &'static [&'static str],
    pub supports_custom_url: bool,
}

/// Curated local models vetted to fit under the 150 MB total active RAM ceiling.
pub const LOCAL_MODELS: &[LocalModelSpec] = &[
    LocalModelSpec {
        id: "ggml-tiny.en-q5_1",
        label: "Whisper Tiny EN (Q5_1) - ~31 MB disk, ~110 MB active RAM",
        disk_mb: 31,
        est_peak_ram_mb: 110,
        download_url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en-q5_1.bin",
    },
    LocalModelSpec {
        id: "ggml-tiny-q5_1",
        label: "Whisper Tiny Multilingual (Q5_1) - ~32 MB disk, ~115 MB active RAM",
        disk_mb: 32,
        est_peak_ram_mb: 115,
        download_url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
    },
    LocalModelSpec {
        id: "ggml-base.en-q5_1",
        label: "Whisper Base EN (Q5_1) - ~57 MB disk, ~142 MB active RAM",
        disk_mb: 57,
        est_peak_ram_mb: 142,
        download_url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin",
    },
];

/// OpenWhispr-inspired BYOK Speech-to-Text Cloud Providers (<35 MB active RAM mode).
pub const STT_PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: "groq",
        label: "Groq (Whisper Turbo)",
        base_url: "https://api.groq.com/openai/v1/audio/transcriptions",
        default_models: &["whisper-large-v3-turbo", "whisper-large-v3"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "openai",
        label: "OpenAI Audio",
        base_url: "https://api.openai.com/v1/audio/transcriptions",
        default_models: &["gpt-4o-mini-transcribe", "gpt-4o-transcribe", "whisper-1"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "deepgram",
        label: "Deepgram Nova",
        base_url: "https://api.deepgram.com/v1/listen",
        default_models: &["nova-3", "nova-2"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "sarvam",
        label: "Sarvam AI (Indic + English)",
        base_url: "https://api.sarvam.ai/speech-to-text",
        default_models: &["saaras:v3", "saarika:v2.5"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "elevenlabs",
        label: "ElevenLabs Scribe",
        base_url: "https://api.elevenlabs.io/v1/speech-to-text",
        default_models: &["scribe_v1"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "custom",
        label: "Custom OpenAI-Compatible Endpoint",
        base_url: "",
        default_models: &["whisper-1"],
        supports_custom_url: true,
    },
];

/// OpenWhispr-inspired BYOK AI Assistant & Text Cleanup Providers.
pub const ASSISTANT_PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: "groq",
        label: "Groq (Ultra-Fast)",
        base_url: "https://api.groq.com/openai/v1/chat/completions",
        default_models: &["llama-3.3-70b-versatile", "llama-3.1-8b-instant"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "gemini",
        label: "Google Gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        default_models: &["gemini-2.5-flash", "gemini-2.5-flash-lite"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "openai",
        label: "OpenAI",
        base_url: "https://api.openai.com/v1/chat/completions",
        default_models: &["gpt-4o-mini", "gpt-4.1-mini"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "anthropic",
        label: "Anthropic Claude",
        base_url: "https://api.anthropic.com/v1/messages",
        default_models: &["claude-3-5-haiku-latest", "claude-sonnet-4-20250514"],
        supports_custom_url: false,
    },
    ProviderSpec {
        id: "custom",
        label: "Custom OpenAI-Compatible Endpoint",
        base_url: "",
        default_models: &["local-model"],
        supports_custom_url: true,
    },
];

const KEYRING_SERVICE: &str = "whisper-lite-byok";

pub fn find_provider<'a>(list: &'a [ProviderSpec], id: &str) -> &'a ProviderSpec {
    list.iter().find(|p| p.id == id).unwrap_or(&list[0])
}

pub fn find_local_model(id: &str) -> &'static LocalModelSpec {
    LOCAL_MODELS
        .iter()
        .find(|m| m.id == id)
        .unwrap_or(&LOCAL_MODELS[0])
}

pub fn local_model_path(models_dir: &Path, model_id: &str) -> std::path::PathBuf {
    let spec = find_local_model(model_id);
    models_dir.join(format!("{}.bin", spec.id))
}

pub fn is_loopback_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "localhost" || lower == "127.0.0.1" || lower == "[::1]"
}

fn extract_authority(after_scheme: &str) -> &str {
    after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(after_scheme)
}

fn extract_host(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return &authority[..=end + 1];
        }
        return authority;
    }
    authority.split(':').next().unwrap_or(authority)
}

/// Validates that custom endpoints use HTTPS, except loopback HTTP for local servers.
pub fn validate_endpoint_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Custom endpoint URL cannot be empty.".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) || trimmed.contains('\\') {
        return Err(
            "Endpoint URL cannot contain whitespace, control chars, or backslashes.".to_string(),
        );
    }

    let scheme_end = trimmed.find("://").ok_or_else(|| {
        "Endpoint URL must start with https:// (or http:// for localhost).".to_string()
    })?;
    let scheme = trimmed[..scheme_end].to_ascii_lowercase();
    let after_scheme = &trimmed[scheme_end + 3..];
    let is_http = match scheme.as_str() {
        "https" => false,
        "http" => true,
        _ => {
            return Err(
                "Endpoint URL must start with https:// (or http:// for localhost).".to_string(),
            );
        }
    };

    let authority = extract_authority(after_scheme);
    if authority.is_empty() {
        return Err("Endpoint URL is missing a host.".to_string());
    }
    if authority.contains('@') {
        return Err("Endpoint URL must not embed credentials.".to_string());
    }

    let host = extract_host(authority);
    if host.is_empty() {
        return Err("Endpoint URL is missing a valid host.".to_string());
    }
    if is_http && !is_loopback_host(host) {
        return Err(
            "Plain HTTP is only allowed for localhost / 127.0.0.1 / [::1]. Use https:// for remote endpoints."
                .to_string(),
        );
    }
    Ok(trimmed.to_string())
}

pub fn endpoint_is_loopback(url: &str) -> bool {
    let after = match url.find("://") {
        Some(idx) => &url[idx + 3..],
        None => url,
    };
    is_loopback_host(extract_host(extract_authority(after)))
}

pub fn resolve_endpoint_url(spec: &ProviderSpec, custom_url: &str) -> Result<String, String> {
    let chosen = if spec.supports_custom_url {
        custom_url
    } else {
        spec.base_url
    };
    validate_endpoint_url(chosen)
}

pub fn save_api_key(slot: &str, secret: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, slot)
        .map_err(|e| format!("Keyring init failed: {e}"))?;
    if secret.trim().is_empty() {
        return match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Failed to delete key from OS keyring: {e}")),
        };
    }
    entry
        .set_password(secret.trim())
        .map_err(|e| format!("Failed to store key in OS keyring: {e}"))
}

pub fn load_api_key(slot: &str) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, slot)
        .map_err(|e| format!("Keyring init failed: {e}"))?;
    match entry.get_password() {
        Ok(val) if !val.is_empty() => Ok(Some(val)),
        Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Failed to read key from OS keyring: {e}")),
    }
}

pub fn has_api_key(slot: &str) -> Result<bool, String> {
    load_api_key(slot).map(|opt| opt.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_local_models_stay_under_150mb_budget() {
        for model in LOCAL_MODELS {
            assert!(
                model.est_peak_ram_mb <= 150,
                "Model {} exceeds 150 MB RAM budget",
                model.id
            );
            assert!(
                model.download_url.starts_with("https://"),
                "Model {} download URL must use HTTPS",
                model.id
            );
        }
    }

    #[test]
    fn provider_dropdowns_have_non_empty_models_and_https_urls() {
        for p in STT_PROVIDERS.iter().chain(ASSISTANT_PROVIDERS.iter()) {
            assert!(
                !p.default_models.is_empty(),
                "Provider {} has no models",
                p.id
            );
            if !p.supports_custom_url {
                assert!(
                    validate_endpoint_url(p.base_url).is_ok(),
                    "Provider {} has invalid URL",
                    p.id
                );
            }
        }
    }

    #[test]
    fn validate_endpoint_url_enforces_https_except_exact_loopback() {
        assert!(validate_endpoint_url("https://api.example.com/v1/chat/completions").is_ok());
        assert!(validate_endpoint_url("http://127.0.0.1:11434/v1/chat/completions").is_ok());
        assert!(validate_endpoint_url("http://localhost:8080/v1/audio/transcriptions").is_ok());
        assert!(validate_endpoint_url("http://[::1]:1234/v1/chat/completions").is_ok());

        assert!(validate_endpoint_url("http://api.openai.com/v1/chat/completions").is_err());
        assert!(validate_endpoint_url("http://localhost.evil.com/v1").is_err());
        assert!(validate_endpoint_url("http://127.0.0.1.attacker.com/v1").is_err());
        assert!(validate_endpoint_url("https://user:pass@api.example.com/v1").is_err());
        assert!(validate_endpoint_url("ftp://api.example.com/file").is_err());
        assert!(validate_endpoint_url("file:///etc/passwd").is_err());
        assert!(validate_endpoint_url("   ").is_err());
    }

    #[test]
    fn endpoint_loopback_check_matches_exact_hosts() {
        assert!(endpoint_is_loopback("http://127.0.0.1:11434/v1"));
        assert!(endpoint_is_loopback("http://localhost/v1"));
        assert!(endpoint_is_loopback("http://[::1]:8000/v1"));
        assert!(!endpoint_is_loopback("https://api.groq.com/openai/v1"));
        assert!(!endpoint_is_loopback("http://localhost.example.com/v1"));
    }
}
