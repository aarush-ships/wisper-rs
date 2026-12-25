#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod memory;
mod paste;
mod pipeline;
mod providers;
mod theme;
mod transcribe;
mod ui;

use config::AppConfig;
use std::env;
use transcribe::LocalWhisperEngine;
use ui::WhisperLiteApp;

fn run_smoke_test() -> Result<(), String> {
    let cfg = AppConfig::default();
    if cfg.max_ram_mb != 150 {
        return Err(format!("Unexpected default max_ram_mb: {}", cfg.max_ram_mb));
    }
    let encoded = toml::to_string_pretty(&cfg).map_err(|e| format!("TOML encode failed: {e}"))?;
    let _: AppConfig = toml::from_str(&encoded).map_err(|e| format!("TOML decode failed: {e}"))?;
    paste::parse_hotkey(&cfg.hotkey)?;
    let wav = audio::encode_wav_16khz_mono(&[0.0_f32; 16]);
    if wav.len() != 76 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("WAV header integrity check failed.".to_string());
    }
    let sample = pipeline::apply_dictionary("open whisper", &cfg.dictionary);
    if sample != "OpenWhispr" {
        return Err(format!("Dictionary transform mismatch: {sample}"));
    }
    let ram = memory::format_ram_readout(memory::current_snapshot(), cfg.max_ram_mb);
    println!(
        "whisper-lite smoke-test PASS | model={} | ram_budget_mb={} | local_whisper={} | {}",
        cfg.local_model_id,
        cfg.max_ram_mb,
        LocalWhisperEngine::is_compiled(),
        ram
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--smoke-test") {
        if let Err(err) = run_smoke_test() {
            eprintln!("whisper-lite smoke-test FAIL | {err}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([680.0, 520.0])
            .with_min_inner_size([520.0, 420.0])
            .with_title("WhisperLite — Ultra-Light Rust Dictation"),
        ..Default::default()
    };

    let config_path = AppConfig::default_path();
    eframe::run_native(
        "WhisperLite",
        options,
        Box::new(move |cc| Ok(Box::new(WhisperLiteApp::new(config_path, &cc.egui_ctx)))),
    )?;
    Ok(())
}
