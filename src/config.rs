//! Single-file TOML configuration (Sayso-inspired) + OpenWhispr BYOK settings.
//! Secrets (API keys) are NEVER written to config.toml; they live in the OS keyring.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionMode {
    LocalUltraLight,
    ByokCloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyMode {
    HoldToTalk,
    TapToToggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantStyle {
    Raw,
    CleanPunctuate,
    Message,
    Email,
    CodeTechnical,
}

impl AssistantStyle {
    pub const ALL: [Self; 5] = [
        Self::Raw,
        Self::CleanPunctuate,
        Self::Message,
        Self::Email,
        Self::CodeTechnical,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw (No AI Edit)",
            Self::CleanPunctuate => "Clean & Punctuate",
            Self::Message => "Concise Message",
            Self::Email => "Structured Email",
            Self::CodeTechnical => "Code & Technical Terms",
        }
    }

    pub fn system_prompt(self) -> &'static str {
        match self {
            Self::Raw => "",
            Self::CleanPunctuate => {
                "Fix punctuation, capitalization, and obvious filler words (um, uh) without changing the speaker's meaning or tone. Return only the cleaned text."
            }
            Self::Message => {
                "Rewrite the dictated transcript as a crisp, natural chat message. Preserve intent and exact facts. Return only the message text."
            }
            Self::Email => {
                "Format the dictated transcript into a clear, polite email body with short paragraphs and accurate punctuation. Return only the email text."
            }
            Self::CodeTechnical => {
                "Preserve technical identifiers, library names, CLI flags, and code terms accurately with clean punctuation. Return only the final text."
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnippetEntry {
    pub trigger: String,
    pub expansion: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub onboarding_complete: bool,
    pub dark_mode: bool,
    pub hotkey: String,
    pub hotkey_mode: HotkeyMode,
    pub transcription_mode: TranscriptionMode,
    pub local_model_id: String,
    pub stt_provider_id: String,
    pub stt_model_id: String,
    pub stt_custom_base_url: String,
    pub assistant_enabled: bool,
    pub assistant_provider_id: String,
    pub assistant_model_id: String,
    pub assistant_custom_base_url: String,
    pub assistant_style: AssistantStyle,
    pub max_ram_mb: u32,
    pub idle_unload_secs: u64,
    pub restore_clipboard: bool,
    pub paste_delay_ms: u64,
    pub vad_threshold: f32,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    pub dictionary: BTreeMap<String, String>,
    pub snippets: Vec<SnippetEntry>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut dictionary = BTreeMap::new();
        dictionary.insert("git hub".to_string(), "GitHub".to_string());
        dictionary.insert("open whisper".to_string(), "OpenWhispr".to_string());

        Self {
            onboarding_complete: false,
            dark_mode: false,
            hotkey: "Ctrl+Space".to_string(),
            hotkey_mode: HotkeyMode::HoldToTalk,
            transcription_mode: TranscriptionMode::LocalUltraLight,
            local_model_id: "ggml-tiny.en-q5_1".to_string(),
            stt_provider_id: "groq".to_string(),
            stt_model_id: "whisper-large-v3-turbo".to_string(),
            stt_custom_base_url: String::new(),
            assistant_enabled: false,
            assistant_provider_id: "groq".to_string(),
            assistant_model_id: "llama-3.3-70b-versatile".to_string(),
            assistant_custom_base_url: String::new(),
            assistant_style: AssistantStyle::CleanPunctuate,
            max_ram_mb: 150,
            idle_unload_secs: 60,
            restore_clipboard: true,
            paste_delay_ms: 45,
            vad_threshold: 0.015,
            minimize_to_tray: true,
            dictionary,
            snippets: vec![SnippetEntry {
                trigger: "/today".to_string(),
                expansion: "{{date}}".to_string(),
            }],
        }
    }
}

impl AppConfig {
    pub fn data_dir() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("whisper-lite")
    }

    pub fn default_path() -> PathBuf {
        Self::data_dir().join("config.toml")
    }

    pub fn models_dir() -> PathBuf {
        Self::data_dir().join("models")
    }

    pub fn load_or_default(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config at {}: {e}", path.display()))?;
        toml::from_str(&raw).map_err(|e| format!("Invalid TOML in {}: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir {}: {e}", parent.display()))?;
        }
        let encoded =
            toml::to_string_pretty(self).map_err(|e| format!("Failed to serialize config: {e}"))?;
        let tmp_path = path.with_extension("toml.tmp");
        fs::write(&tmp_path, encoded)
            .map_err(|e| format!("Failed to write temp config at {}: {e}", tmp_path.display()))?;
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to finalize config at {}: {err}",
                path.display()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_enforces_ram_budget_and_roundtrips() {
        let cfg = AppConfig::default();
        assert_eq!(cfg.max_ram_mb, 150);
        assert!(!cfg.dark_mode);
        assert!(cfg.minimize_to_tray);
        assert_eq!(cfg.local_model_id, "ggml-tiny.en-q5_1");
        let serialized = toml::to_string_pretty(&cfg).expect("serialize");
        assert!(!serialized.contains("api_key"));
        assert!(!serialized.contains("secret"));
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.hotkey, "Ctrl+Space");
        assert_eq!(
            parsed.dictionary.get("git hub").map(String::as_str),
            Some("GitHub")
        );
    }

    #[test]
    fn assistant_styles_provide_non_empty_prompts_except_raw() {
        assert!(AssistantStyle::Raw.system_prompt().is_empty());
        for style in &AssistantStyle::ALL[1..] {
            assert!(!style.system_prompt().is_empty());
        }
    }

    #[test]
    fn legacy_config_without_minimize_to_tray_defaults_true() {
        let mut raw = toml::to_string_pretty(&AppConfig::default()).expect("serialize");
        raw = raw
            .lines()
            .filter(|line| !line.starts_with("minimize_to_tray"))
            .collect::<Vec<_>>()
            .join("\n");
        let parsed: AppConfig = toml::from_str(&raw).expect("legacy parse");
        assert!(parsed.minimize_to_tray);
    }
}
