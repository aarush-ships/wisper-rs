//! Native Rust egui UI: OpenWhispr 6-step Walkthrough, BYOK Provider Dropdowns,
//! Dictionary & Snippets editor, Zero-Lost-Text History, Settings, and Floating Dictation Pill.

use crate::audio::{encode_wav_16khz_mono, AudioRecorder};
use crate::config::{AppConfig, AssistantStyle, HotkeyMode, SnippetEntry, TranscriptionMode};
use crate::memory::{self, MemorySnapshot};
use crate::paste::{
    active_monitor_work_area, apply_pill_noactivate, copy_to_clipboard, paste_and_restore,
    read_clipboard_text, spawn_hotkey_listener, spawn_tray_listeners, HotkeyService, HotkeySignal,
    TrayAction, TrayService,
};
use crate::pipeline::{
    apply_dictionary, expand_snippets, needs_clipboard_for_snippets, DictationHistory, HistoryItem,
};
use crate::providers::{
    find_local_model, find_provider, has_api_key, local_model_path, save_api_key,
    validate_endpoint_url, ASSISTANT_PROVIDERS, LOCAL_MODELS, STT_PROVIDERS,
};
use crate::theme::{apply_theme, card_frame, primary_button, ThemeTokens};
use crate::transcribe::{
    build_dictionary_hint, run_assistant_cleanup, spawn_model_download, transcribe_cloud_stt,
    DownloadState, LocalWhisperEngine, WorkerEvent,
};
use chrono::Local;
use egui::{
    ComboBox, Context, DragValue, ProgressBar, RichText, Rounding, ScrollArea, Stroke,
    ViewportBuilder, ViewportCommand, ViewportId,
};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PILL_TITLE: &str = "WhisperLite Pill";
const PILL_WIDTH: f32 = 372.0;
const PILL_HEIGHT: f32 = 56.0;
const WAVE_BARS: usize = 16;
const BANNER_MAX_CHARS: usize = 72;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dictate,
    ModelsByok,
    Dictionary,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BannerTone {
    Info,
    Active,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DictationPhase {
    Idle,
    Recording,
    Transcribing,
}

pub struct WhisperLiteApp {
    config: AppConfig,
    config_path: PathBuf,
    models_dir: PathBuf,
    walkthrough_step: usize,
    active_tab: Tab,
    phase: DictationPhase,
    recorder: Option<AudioRecorder>,
    record_started_at: Option<Instant>,
    recorded_secs: f32,
    pill_position: Option<egui::Pos2>,
    wave_history: [f32; WAVE_BARS],
    last_wave_tick: Instant,
    hotkey_input: String,
    hotkey_service: Option<HotkeyService>,
    hotkey_listener_started: bool,
    tray_service: Option<TrayService>,
    allow_exit: bool,
    engine: Arc<Mutex<LocalWhisperEngine>>,
    download_state: Option<Arc<DownloadState>>,
    worker_tx: Sender<WorkerEvent>,
    worker_rx: Receiver<WorkerEvent>,
    stt_key_input: String,
    assistant_key_input: String,
    stt_key_present: Option<bool>,
    assistant_key_present: Option<bool>,
    new_dict_from: String,
    new_dict_to: String,
    new_snip_trigger: String,
    new_snip_expand: String,
    sandbox_input: String,
    sandbox_output: String,
    status_banner: String,
    banner_tone: BannerTone,
    ram_snapshot: Option<MemorySnapshot>,
    last_ram_poll: Instant,
    last_idle_check: Instant,
    history: DictationHistory,
}

impl WhisperLiteApp {
    pub fn new(config_path: PathBuf, egui_ctx: &Context) -> Self {
        let mut init_warnings = Vec::new();
        let config = match AppConfig::load_or_default(&config_path) {
            Ok(cfg) => cfg,
            Err(err) => {
                init_warnings.push(err);
                AppConfig::default()
            }
        };

        let (worker_tx, worker_rx) = mpsc::channel();
        let hotkey_input = config.hotkey.clone();
        let (hotkey_service, hotkey_listener_started) = match HotkeyService::new(&config.hotkey) {
            Ok(svc) => {
                let tx_hk = worker_tx.clone();
                let ctx_hk = egui_ctx.clone();
                spawn_hotkey_listener(svc.active_id_handle(), move |sig| {
                    let _ = tx_hk.send(WorkerEvent::Hotkey(sig));
                    ctx_hk.request_repaint();
                });
                (Some(svc), true)
            }
            Err(err) => {
                init_warnings.push(err);
                (None, false)
            }
        };

        let tray_service = match TrayService::new() {
            Ok(svc) => {
                let (show_id, toggle_id, quit_id) = svc.ids();
                let tx_tray = Mutex::new(worker_tx.clone());
                let ctx_tray = egui_ctx.clone();
                spawn_tray_listeners(show_id, toggle_id, quit_id, move |action| {
                    if action == TrayAction::Show {
                        ctx_tray
                            .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
                        ctx_tray.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
                    }
                    if let Ok(tx) = tx_tray.lock() {
                        let _ = tx.send(WorkerEvent::Tray(action));
                    }
                    ctx_tray.request_repaint();
                });
                Some(svc)
            }
            Err(err) => {
                init_warnings.push(err);
                None
            }
        };

        let now = Instant::now();
        let ram_snapshot = memory::current_snapshot();
        let models_dir = AppConfig::models_dir();
        let mut app = Self {
            config,
            config_path,
            models_dir,
            walkthrough_step: 0,
            active_tab: Tab::Dictate,
            phase: DictationPhase::Idle,
            recorder: None,
            record_started_at: None,
            recorded_secs: 0.0,
            pill_position: None,
            wave_history: [0.0; WAVE_BARS],
            last_wave_tick: now,
            hotkey_input,
            hotkey_service,
            hotkey_listener_started,
            tray_service,
            allow_exit: false,
            engine: Arc::new(Mutex::new(LocalWhisperEngine::new())),
            download_state: None,
            worker_tx,
            worker_rx,
            stt_key_input: String::new(),
            assistant_key_input: String::new(),
            stt_key_present: None,
            assistant_key_present: None,
            new_dict_from: String::new(),
            new_dict_to: String::new(),
            new_snip_trigger: String::new(),
            new_snip_expand: String::new(),
            sandbox_input: String::new(),
            sandbox_output: String::new(),
            status_banner: String::new(),
            banner_tone: BannerTone::Info,
            ram_snapshot,
            last_ram_poll: now,
            last_idle_check: now,
            history: DictationHistory::new(100),
        };
        init_warnings.extend(app.refresh_key_presence_collect());
        if init_warnings.is_empty() {
            app.set_status(BannerTone::Info, "Idle | Model unloaded");
        } else {
            app.set_status(BannerTone::Warning, init_warnings.join(" | "));
        }
        app
    }

    fn set_status(&mut self, tone: BannerTone, msg: impl Into<String>) {
        self.banner_tone = tone;
        self.status_banner = msg.into();
    }

    fn persist(&mut self) -> bool {
        if let Err(err) = self.config.save(&self.config_path) {
            self.set_status(BannerTone::Error, format!("Config save error: {err}"));
            return false;
        }
        true
    }

    fn refresh_key_presence_collect(&mut self) -> Vec<String> {
        let mut errs = Vec::new();
        match has_api_key(&format!("stt:{}", self.config.stt_provider_id)) {
            Ok(present) => self.stt_key_present = Some(present),
            Err(err) => {
                self.stt_key_present = None;
                errs.push(err);
            }
        }
        match has_api_key(&format!("assistant:{}", self.config.assistant_provider_id)) {
            Ok(present) => self.assistant_key_present = Some(present),
            Err(err) => {
                self.assistant_key_present = None;
                errs.push(err);
            }
        }
        errs
    }

    fn refresh_key_presence(&mut self) {
        let errs = self.refresh_key_presence_collect();
        if !errs.is_empty() {
            self.set_status(BannerTone::Warning, errs.join(" | "));
        }
    }

    fn apply_hotkey(&mut self, ctx: &Context) {
        let candidate = self.hotkey_input.trim().to_string();
        let result = match self.hotkey_service.as_mut() {
            Some(svc) => svc.rebind(&candidate),
            None => HotkeyService::new(&candidate).map(|svc| {
                if !self.hotkey_listener_started {
                    let tx_hk = self.worker_tx.clone();
                    let ctx_hk = ctx.clone();
                    spawn_hotkey_listener(svc.active_id_handle(), move |sig| {
                        let _ = tx_hk.send(WorkerEvent::Hotkey(sig));
                        ctx_hk.request_repaint();
                    });
                    self.hotkey_listener_started = true;
                }
                self.hotkey_service = Some(svc);
            }),
        };
        match result {
            Ok(()) => {
                self.config.hotkey = candidate.clone();
                if self.persist() {
                    self.set_status(
                        BannerTone::Info,
                        format!("Global hotkey bound: {candidate}"),
                    );
                }
            }
            Err(err) => self.set_status(BannerTone::Error, err),
        }
    }

    fn compute_pill_position(&self, ctx: &Context) -> Option<egui::Pos2> {
        let (left, _top, right, bottom) = active_monitor_work_area()?;
        let ppp = ctx.pixels_per_point().max(1.0);
        let work_left = left / ppp;
        let work_width = (right - left) / ppp;
        let work_bottom = bottom / ppp;
        Some(egui::pos2(
            work_left + (work_width - PILL_WIDTH) * 0.5,
            work_bottom - PILL_HEIGHT - 24.0,
        ))
    }

    fn start_recording(&mut self, ctx: &Context) {
        if self.phase != DictationPhase::Idle {
            return;
        }
        self.pill_position = self.compute_pill_position(ctx);
        match AudioRecorder::start() {
            Ok(rec) => {
                self.recorder = Some(rec);
                self.phase = DictationPhase::Recording;
                self.record_started_at = Some(Instant::now());
                self.recorded_secs = 0.0;
                self.wave_history = [0.0; WAVE_BARS];
                self.set_status(BannerTone::Active, "Listening | VAD active");
            }
            Err(err) => self.set_status(BannerTone::Error, err),
        }
    }

    fn cancel_recording(&mut self) {
        self.recorder.take();
        self.phase = DictationPhase::Idle;
        self.record_started_at = None;
        self.recorded_secs = 0.0;
        self.wave_history = [0.0; WAVE_BARS];
        self.set_status(BannerTone::Info, "Dictation cancelled.");
    }

    fn finish_recording(&mut self, ctx: &Context) {
        let Some(rec) = self.recorder.take() else {
            return;
        };
        self.recorded_secs = self
            .record_started_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        let overflowed = rec.overflowed();
        let samples = match rec.stop_and_prepare(self.config.vad_threshold) {
            Ok(s) => s,
            Err(err) => {
                self.phase = DictationPhase::Idle;
                self.record_started_at = None;
                self.wave_history = [0.0; WAVE_BARS];
                self.set_status(BannerTone::Error, err);
                return;
            }
        };
        if samples.is_empty() {
            self.phase = DictationPhase::Idle;
            self.record_started_at = None;
            self.wave_history = [0.0; WAVE_BARS];
            self.set_status(
                BannerTone::Warning,
                "No speech detected (VAD trimmed silence).",
            );
            return;
        }

        self.phase = DictationPhase::Transcribing;
        let status = if overflowed {
            "Transcribing (hit 60s capture cap)..."
        } else {
            "Transcribing..."
        };
        self.set_status(BannerTone::Active, status);

        let cfg = self.config.clone();
        let models_dir = self.models_dir.clone();
        let engine = Arc::clone(&self.engine);
        let tx = self.worker_tx.clone();
        let ram_snap = self.ram_snapshot;
        let wake_ctx = ctx.clone();

        thread::spawn(move || {
            let evt = execute_transcription_job(samples, cfg, models_dir, engine, ram_snap);
            let _ = tx.send(evt);
            wake_ctx.request_repaint();
        });
    }

    fn handle_worker_events(&mut self, ctx: &Context) {
        while let Ok(evt) = self.worker_rx.try_recv() {
            match evt {
                WorkerEvent::Hotkey(sig) => self.handle_hotkey_signal(sig, ctx),
                WorkerEvent::Tray(action) => self.handle_tray_action(action, ctx),
                WorkerEvent::ModelDownloaded { model_id, result } => {
                    self.download_state = None;
                    match result {
                        Ok(path) => self.set_status(
                            BannerTone::Info,
                            format!("Model '{model_id}' ready at {}", path.display()),
                        ),
                        Err(err) => self.set_status(BannerTone::Warning, err),
                    }
                }
                WorkerEvent::TranscriptionDone {
                    raw_text,
                    final_text,
                    engine_label,
                    ai_note,
                    latency_ms,
                    error,
                } => self.handle_transcription_done(
                    ctx,
                    raw_text,
                    final_text,
                    engine_label,
                    ai_note,
                    latency_ms,
                    error,
                ),
                WorkerEvent::PasteDone { history_id, result } => {
                    self.handle_paste_done(history_id, result);
                }
            }
        }
    }

    fn handle_hotkey_signal(&mut self, sig: HotkeySignal, ctx: &Context) {
        match (self.config.hotkey_mode, sig) {
            (HotkeyMode::HoldToTalk, HotkeySignal::Pressed) => self.start_recording(ctx),
            (HotkeyMode::HoldToTalk, HotkeySignal::Released) => {
                if self.phase == DictationPhase::Recording {
                    self.finish_recording(ctx);
                }
            }
            (HotkeyMode::TapToToggle, HotkeySignal::Pressed) => {
                if self.phase == DictationPhase::Idle {
                    self.start_recording(ctx);
                } else if self.phase == DictationPhase::Recording {
                    self.finish_recording(ctx);
                }
            }
            (HotkeyMode::TapToToggle, HotkeySignal::Released) => {}
        }
    }

    fn handle_tray_action(&mut self, action: TrayAction, ctx: &Context) {
        match action {
            TrayAction::Show => {
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            TrayAction::ToggleDictation => {
                if self.phase == DictationPhase::Idle {
                    self.start_recording(ctx);
                } else if self.phase == DictationPhase::Recording {
                    self.finish_recording(ctx);
                }
            }
            TrayAction::Quit => {
                self.allow_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_transcription_done(
        &mut self,
        ctx: &Context,
        raw_text: String,
        final_text: String,
        engine_label: String,
        ai_note: Option<String>,
        latency_ms: u64,
        error: Option<String>,
    ) {
        self.phase = DictationPhase::Idle;
        self.record_started_at = None;
        if let Some(err) = error {
            self.set_status(BannerTone::Error, err);
            return;
        }
        if final_text.trim().is_empty() {
            self.set_status(BannerTone::Warning, "Engine returned an empty transcript.");
            return;
        }

        let id = self.history.push(HistoryItem {
            id: 0,
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            raw_text,
            final_text: final_text.clone(),
            engine_label: engine_label.clone(),
            paste_succeeded: false,
            status_note: ai_note.clone(),
        });
        let msg = match ai_note.as_deref() {
            Some(note) => format!("Pasting ({latency_ms} ms) | {note}"),
            None => format!("Pasting ({latency_ms} ms via {engine_label})..."),
        };
        let tone = if ai_note.is_some() {
            BannerTone::Warning
        } else {
            BannerTone::Active
        };
        self.set_status(tone, msg);
        self.spawn_paste_job(ctx, id, final_text, 0);
    }

    fn spawn_paste_job(&self, ctx: &Context, history_id: u64, text: String, delay_before_ms: u64) {
        let restore = self.config.restore_clipboard;
        let paste_delay_ms = self.config.paste_delay_ms;
        let tx = self.worker_tx.clone();
        let wake_ctx = ctx.clone();
        thread::spawn(move || {
            if delay_before_ms > 0 {
                thread::sleep(Duration::from_millis(delay_before_ms));
            }
            let result = paste_and_restore(&text, restore, paste_delay_ms);
            let _ = tx.send(WorkerEvent::PasteDone { history_id, result });
            wake_ctx.request_repaint();
        });
    }

    fn handle_paste_done(&mut self, history_id: u64, result: Result<(), String>) {
        let existing_note = self
            .history
            .get(history_id)
            .and_then(|h| h.status_note.clone());
        match result {
            Ok(()) => {
                self.history
                    .update_paste_result(history_id, true, existing_note.clone());
                if let Some(note) = existing_note {
                    self.set_status(BannerTone::Warning, format!("Pasted | {note}"));
                } else {
                    self.set_status(BannerTone::Info, "Pasted successfully.");
                }
            }
            Err(err) => {
                let note = match existing_note {
                    Some(prev) => format!("Paste failed: {err} | {prev}"),
                    None => format!("Paste failed: {err}"),
                };
                self.history
                    .update_paste_result(history_id, false, Some(note.clone()));
                self.set_status(BannerTone::Warning, format!("Saved to History | {note}"));
            }
        }
    }

    fn tick_background_state(&mut self, ctx: &Context) {
        if self.last_ram_poll.elapsed() >= Duration::from_secs(1) {
            self.ram_snapshot = memory::current_snapshot();
            self.last_ram_poll = Instant::now();
        }
        if self.phase == DictationPhase::Idle
            && self.last_idle_check.elapsed() >= Duration::from_secs(1)
        {
            self.last_idle_check = Instant::now();
            let unloaded = self
                .engine
                .try_lock()
                .is_ok_and(|mut guard| guard.unload_if_idle(self.config.idle_unload_secs));
            if unloaded {
                self.set_status(
                    BannerTone::Info,
                    format!(
                        "Idle timeout ({}s) | Model unloaded",
                        self.config.idle_unload_secs
                    ),
                );
            }
        }
        if self.phase == DictationPhase::Recording
            && self.last_wave_tick.elapsed() >= Duration::from_millis(45)
        {
            self.last_wave_tick = Instant::now();
            let (rms, stream_err) = match self.recorder.as_ref() {
                Some(rec) => (rec.live_rms(), rec.take_error()),
                None => (0.0, None),
            };
            if let Some(err) = stream_err {
                self.recorder.take();
                self.phase = DictationPhase::Idle;
                self.record_started_at = None;
                self.recorded_secs = 0.0;
                self.wave_history = [0.0; WAVE_BARS];
                self.set_status(BannerTone::Error, format!("Microphone error: {err}"));
            } else {
                self.wave_history.rotate_left(1);
                self.wave_history[WAVE_BARS - 1] = rms;
            }
        }

        let wait = if self.phase != DictationPhase::Idle || self.download_state.is_some() {
            Duration::from_millis(45)
        } else {
            Duration::from_secs(1)
        };
        ctx.request_repaint_after(wait);
    }

    fn handle_close_request(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_exit
            && self.config.minimize_to_tray
            && self.tray_service.is_some()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    fn render_floating_pill(&mut self, ctx: &Context, tokens: ThemeTokens) {
        if self.phase == DictationPhase::Idle {
            return;
        }
        let mut builder = ViewportBuilder::default()
            .with_title(PILL_TITLE)
            .with_inner_size([PILL_WIDTH, PILL_HEIGHT])
            .with_decorations(false)
            .with_always_on_top()
            .with_active(false)
            .with_taskbar(false)
            .with_resizable(false);
        if let Some(pos) = self.pill_position {
            builder = builder.with_position(pos);
        }

        let phase = self.phase;
        let elapsed_secs = if phase == DictationPhase::Recording {
            self.record_started_at
                .map(|t| t.elapsed().as_secs_f32())
                .unwrap_or(0.0)
        } else {
            self.recorded_secs
        };
        let bars = self.wave_history;
        let dark_mode = self.config.dark_mode;
        let mut req_cancel = false;
        let mut req_done = false;

        ctx.show_viewport_immediate(
            ViewportId::from_hash_of("whisperlite_pill"),
            builder,
            |pill_ctx, _class| {
                apply_pill_noactivate(PILL_TITLE);
                apply_theme(pill_ctx, dark_mode);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::none()
                            .fill(tokens.surface)
                            .stroke(Stroke::new(1.0_f32, tokens.border))
                            .rounding(Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0)),
                    )
                    .show(pill_ctx, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
                        ui.horizontal_centered(|ui| {
                            let badge = if phase == DictationPhase::Recording {
                                "REC"
                            } else {
                                "STT"
                            };
                            ui.label(
                                RichText::new(badge)
                                    .color(tokens.accent)
                                    .strong()
                                    .monospace(),
                            );
                            paint_waveform(ui, &bars, tokens, egui::vec2(84.0, 24.0));
                            let mins = (elapsed_secs as u32) / 60;
                            let secs = elapsed_secs % 60.0;
                            ui.label(
                                RichText::new(format!("{mins:02}:{secs:04.1}"))
                                    .color(tokens.ink)
                                    .monospace(),
                            );
                            if phase == DictationPhase::Recording {
                                if ui.button("Cancel").clicked() {
                                    req_cancel = true;
                                }
                                if ui.add(primary_button("Done", tokens)).clicked() {
                                    req_done = true;
                                }
                            }
                        });
                    });
            },
        );

        if req_cancel {
            self.cancel_recording();
        } else if req_done {
            self.finish_recording(ctx);
        }
    }

    fn render_walkthrough(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        const TOTAL_STEPS: usize = 6;
        ui.horizontal(|ui| {
            ui.heading(RichText::new("WhisperLite Setup").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "Step {} of {TOTAL_STEPS}",
                        self.walkthrough_step + 1
                    ))
                    .color(tokens.muted)
                    .monospace(),
                );
            });
        });
        ui.separator();
        ui.add_space(8.0);

        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            match self.walkthrough_step {
                0 => {
                    ui.label("Pure-Rust voice dictation engineered for <150 MB active RAM.");
                    ui.add_space(4.0);
                    ui.label("Keep speech on-device with quantized Whisper Q5_1 weights, or stream trimmed WAV audio with your own BYOK cloud keys.");
                }
                1 => {
                    ui.label("Choose your default speech engine:");
                    ui.radio_value(
                        &mut self.config.transcription_mode,
                        TranscriptionMode::LocalUltraLight,
                        "Local Ultra-Light (Quantized Whisper Q5_1, <= 142 MB active RAM)",
                    );
                    ui.radio_value(
                        &mut self.config.transcription_mode,
                        TranscriptionMode::ByokCloud,
                        "BYOK Cloud API (<= 35 MB active RAM, zero local weights)",
                    );
                    ui.add_space(8.0);
                    self.render_local_model_section(ctx, ui, tokens);
                }
                2 => self.render_hotkey_controls(ctx, ui),
                3 => {
                    ui.checkbox(
                        &mut self.config.assistant_enabled,
                        "Enable AI Cleanup & Assistant (BYOK)",
                    );
                    ui.add_space(8.0);
                    self.render_byok_dropdowns(ui, tokens);
                }
                4 => {
                    ui.label("Add custom names, acronyms, or technical terms:");
                    ui.add_space(8.0);
                    self.render_dictionary_editor(ui, tokens);
                }
                _ => self.render_walkthrough_sandbox(ui, tokens),
            }
        });

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if self.walkthrough_step > 0 && ui.button("Back").clicked() {
                self.walkthrough_step -= 1;
            }
            if self.walkthrough_step + 1 < TOTAL_STEPS {
                if ui.add(primary_button("Continue", tokens)).clicked() {
                    self.walkthrough_step += 1;
                    self.persist();
                }
            } else if ui.add(primary_button("Finish Setup", tokens)).clicked() {
                self.config.onboarding_complete = true;
                self.persist();
            }
            if ui.button("Skip").clicked() {
                self.config.onboarding_complete = true;
                self.persist();
            }
        });
    }

    fn render_walkthrough_sandbox(&mut self, ui: &mut egui::Ui, tokens: ThemeTokens) {
        ui.label("Test dictionary & snippet expansion before finishing setup:");
        ui.text_edit_singleline(&mut self.sandbox_input);
        if ui.button("Run Test Transform").clicked() {
            let after_dict = apply_dictionary(&self.sandbox_input, &self.config.dictionary);
            let clip = if needs_clipboard_for_snippets(&after_dict, &self.config.snippets) {
                match read_clipboard_text() {
                    Ok(Some(text)) => text,
                    Ok(None) => String::new(),
                    Err(err) => {
                        self.set_status(
                            BannerTone::Warning,
                            format!("Clipboard read error: {err}"),
                        );
                        String::new()
                    }
                }
            } else {
                String::new()
            };
            self.sandbox_output = expand_snippets(&after_dict, &self.config.snippets, &clip);
            self.set_status(
                BannerTone::Info,
                format!("Preview: {}", self.sandbox_output),
            );
        }
        if !self.sandbox_output.is_empty() {
            ui.add_space(8.0);
            ui.label(
                RichText::new(&self.sandbox_output)
                    .color(tokens.ink)
                    .strong(),
            );
        }
    }

    fn render_local_model_section(
        &mut self,
        ctx: &Context,
        ui: &mut egui::Ui,
        tokens: ThemeTokens,
    ) {
        let current = find_local_model(&self.config.local_model_id);
        ComboBox::from_label("Local Model (<150 MB)")
            .selected_text(current.label)
            .show_ui(ui, |ui| {
                for spec in LOCAL_MODELS {
                    ui.selectable_value(
                        &mut self.config.local_model_id,
                        spec.id.to_string(),
                        spec.label,
                    );
                }
            });

        let model_path = local_model_path(&self.models_dir, &self.config.local_model_id);
        let installed = model_path.exists();
        let loaded_id = self
            .engine
            .try_lock()
            .ok()
            .and_then(|g| g.loaded_model_id().map(str::to_owned));

        let disk_label = if installed {
            format!("Installed (~{} MB)", current.disk_mb)
        } else {
            format!("Not downloaded (~{} MB)", current.disk_mb)
        };
        let runtime_label = if !LocalWhisperEngine::is_compiled() {
            "Local engine not bundled in build".to_string()
        } else if let Some(ref id) = loaded_id {
            format!("Loaded: {id}")
        } else {
            "Unloaded".to_string()
        };
        ui.label(
            RichText::new(format!("{disk_label} | {runtime_label}"))
                .color(tokens.muted)
                .monospace(),
        );

        let active_dl = self.download_state.clone();
        if let Some(dl) = active_dl {
            let pct = dl.progress_fraction();
            let got_mb = dl.downloaded.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0);
            let total_mb = dl.total.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0);
            let text = if total_mb > 0.0 {
                format!(
                    "Downloading {} ({got_mb:.1} / {total_mb:.1} MB)",
                    dl.model_id
                )
            } else {
                format!("Downloading {} ({got_mb:.1} MB)", dl.model_id)
            };
            ui.add(ProgressBar::new(pct).text(text));
            if ui.button("Cancel Download").clicked() {
                dl.cancel.store(true, Ordering::Relaxed);
            }
        } else {
            ui.horizontal(|ui| {
                let dl_label = if installed {
                    "Re-verify / Redownload"
                } else {
                    "Download Model"
                };
                if ui.button(dl_label).clicked() {
                    let state = Arc::new(DownloadState::new(self.config.local_model_id.clone()));
                    spawn_model_download(
                        self.config.local_model_id.clone(),
                        self.models_dir.clone(),
                        Arc::clone(&state),
                        self.worker_tx.clone(),
                        ctx.clone(),
                    );
                    self.download_state = Some(state);
                    self.set_status(
                        BannerTone::Active,
                        format!("Downloading {}...", self.config.local_model_id),
                    );
                }
                if loaded_id.is_some() && ui.button("Unload Now").clicked() {
                    let unloaded = self
                        .engine
                        .try_lock()
                        .is_ok_and(|mut guard| guard.unload_now());
                    if unloaded {
                        self.set_status(BannerTone::Info, "Local Whisper model unloaded.");
                    }
                }
            });
        }
    }

    fn render_byok_dropdowns(&mut self, ui: &mut egui::Ui, tokens: ThemeTokens) {
        let prev_stt = self.config.stt_provider_id.clone();
        let stt = find_provider(STT_PROVIDERS, &self.config.stt_provider_id);
        ComboBox::from_label("STT Cloud Provider")
            .selected_text(stt.label)
            .show_ui(ui, |ui| {
                for p in STT_PROVIDERS {
                    if ui
                        .selectable_value(
                            &mut self.config.stt_provider_id,
                            p.id.to_string(),
                            p.label,
                        )
                        .clicked()
                    {
                        self.config.stt_model_id = p.default_models[0].to_string();
                    }
                }
            });
        if prev_stt != self.config.stt_provider_id {
            self.stt_key_input.clear();
            self.refresh_key_presence();
        }

        let stt_now = find_provider(STT_PROVIDERS, &self.config.stt_provider_id);
        ComboBox::from_label("STT Model")
            .selected_text(&self.config.stt_model_id)
            .show_ui(ui, |ui| {
                for m in stt_now.default_models {
                    ui.selectable_value(&mut self.config.stt_model_id, (*m).to_string(), *m);
                }
            });
        if stt_now.supports_custom_url {
            ui.horizontal(|ui| {
                ui.label("STT Base URL:");
                ui.text_edit_singleline(&mut self.config.stt_custom_base_url);
            });
        }
        self.render_key_row(ui, tokens, "STT API Key", "stt", true);

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        let prev_asst = self.config.assistant_provider_id.clone();
        let asst = find_provider(ASSISTANT_PROVIDERS, &self.config.assistant_provider_id);
        ComboBox::from_label("AI Assistant Provider")
            .selected_text(asst.label)
            .show_ui(ui, |ui| {
                for p in ASSISTANT_PROVIDERS {
                    if ui
                        .selectable_value(
                            &mut self.config.assistant_provider_id,
                            p.id.to_string(),
                            p.label,
                        )
                        .clicked()
                    {
                        self.config.assistant_model_id = p.default_models[0].to_string();
                    }
                }
            });
        if prev_asst != self.config.assistant_provider_id {
            self.assistant_key_input.clear();
            self.refresh_key_presence();
        }

        let asst_now = find_provider(ASSISTANT_PROVIDERS, &self.config.assistant_provider_id);
        ComboBox::from_label("AI Assistant Model")
            .selected_text(&self.config.assistant_model_id)
            .show_ui(ui, |ui| {
                for m in asst_now.default_models {
                    ui.selectable_value(&mut self.config.assistant_model_id, (*m).to_string(), *m);
                }
            });
        if asst_now.supports_custom_url {
            ui.horizontal(|ui| {
                ui.label("Assistant Base URL:");
                ui.text_edit_singleline(&mut self.config.assistant_custom_base_url);
            });
        }
        ComboBox::from_label("Output Style")
            .selected_text(self.config.assistant_style.label())
            .show_ui(ui, |ui| {
                for st in AssistantStyle::ALL {
                    ui.selectable_value(&mut self.config.assistant_style, st, st.label());
                }
            });
        self.render_key_row(ui, tokens, "Assistant API Key", "assistant", false);
    }

    fn render_key_row(
        &mut self,
        ui: &mut egui::Ui,
        tokens: ThemeTokens,
        label: &str,
        prefix: &str,
        is_stt: bool,
    ) {
        let provider_id = if is_stt {
            self.config.stt_provider_id.clone()
        } else {
            self.config.assistant_provider_id.clone()
        };
        let slot = format!("{prefix}:{provider_id}");
        let presence = if is_stt {
            self.stt_key_present
        } else {
            self.assistant_key_present
        };

        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{label}:"));
            let buf = if is_stt {
                &mut self.stt_key_input
            } else {
                &mut self.assistant_key_input
            };
            ui.add(
                egui::TextEdit::singleline(buf)
                    .password(true)
                    .desired_width(140.0),
            );
            if ui.button("Save Key").clicked() {
                let secret = buf.clone();
                match save_api_key(&slot, &secret) {
                    Ok(()) => {
                        buf.clear();
                        self.refresh_key_presence();
                        self.set_status(
                            BannerTone::Info,
                            format!("{label} updated in OS Credential Manager."),
                        );
                    }
                    Err(err) => self.set_status(BannerTone::Error, err),
                }
            }
            if presence == Some(true) && ui.button("Clear").clicked() {
                match save_api_key(&slot, "") {
                    Ok(()) => {
                        self.refresh_key_presence();
                        self.set_status(BannerTone::Info, format!("{label} removed from keyring."));
                    }
                    Err(err) => self.set_status(BannerTone::Error, err),
                }
            }
            let badge = match presence {
                Some(true) => ("Key stored", tokens.success),
                Some(false) => ("No key", tokens.muted),
                None => ("Keyring err", tokens.warning),
            };
            ui.label(RichText::new(badge.0).color(badge.1));
        });
    }

    fn render_hotkey_controls(&mut self, ctx: &Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Global hotkey:");
            ui.add(egui::TextEdit::singleline(&mut self.hotkey_input).desired_width(160.0));
            if ui.button("Apply Hotkey").clicked() {
                self.apply_hotkey(ctx);
            }
        });
        ui.horizontal(|ui| {
            if ui
                .radio_value(
                    &mut self.config.hotkey_mode,
                    HotkeyMode::HoldToTalk,
                    "Hold to Talk",
                )
                .changed()
                | ui.radio_value(
                    &mut self.config.hotkey_mode,
                    HotkeyMode::TapToToggle,
                    "Tap to Toggle",
                )
                .changed()
            {
                self.persist();
            }
        });
    }

    fn render_dictionary_editor(&mut self, ui: &mut egui::Ui, tokens: ThemeTokens) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_dict_from)
                    .hint_text("Spoken phrase")
                    .desired_width(160.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.new_dict_to)
                    .hint_text("Replacement")
                    .desired_width(160.0),
            );
            if ui.button("Add Word").clicked() {
                let from = self.new_dict_from.trim().to_string();
                let to = self.new_dict_to.trim().to_string();
                if from.is_empty() || to.is_empty() {
                    self.set_status(
                        BannerTone::Warning,
                        "Enter both a spoken phrase and replacement.",
                    );
                } else {
                    self.config.dictionary.insert(from, to);
                    self.new_dict_from.clear();
                    self.new_dict_to.clear();
                    self.persist();
                }
            }
        });

        let mut remove_key = None;
        ScrollArea::vertical()
            .id_salt("dict_scroll")
            .max_height(150.0)
            .show(ui, |ui| {
                for (from, to) in &self.config.dictionary {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(from).color(tokens.muted));
                        ui.label("->");
                        ui.label(RichText::new(to).color(tokens.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Delete").clicked() {
                                remove_key = Some(from.clone());
                            }
                        });
                    });
                    ui.separator();
                }
            });
        if let Some(key) = remove_key {
            self.config.dictionary.remove(&key);
            self.persist();
        }
    }

    fn render_snippets_editor(&mut self, ui: &mut egui::Ui, tokens: ThemeTokens) {
        ui.label(
            RichText::new("Dynamic placeholders: {{date}}, {{time}}, {{weekday}}, {{clipboard}}")
                .color(tokens.muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.new_snip_trigger)
                    .hint_text("/trigger")
                    .desired_width(120.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.new_snip_expand)
                    .hint_text("Expansion text")
                    .desired_width(200.0),
            );
            if ui.button("Add Snippet").clicked() {
                let trigger = self.new_snip_trigger.trim().to_string();
                let expansion = self.new_snip_expand.trim().to_string();
                if trigger.is_empty() || expansion.is_empty() {
                    self.set_status(
                        BannerTone::Warning,
                        "Enter both a snippet trigger and expansion.",
                    );
                } else {
                    self.config
                        .snippets
                        .push(SnippetEntry { trigger, expansion });
                    self.new_snip_trigger.clear();
                    self.new_snip_expand.clear();
                    self.persist();
                }
            }
        });

        let mut remove_idx = None;
        ScrollArea::vertical()
            .id_salt("snip_scroll")
            .max_height(150.0)
            .show(ui, |ui| {
                for (idx, snip) in self.config.snippets.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&snip.trigger)
                                .monospace()
                                .color(tokens.accent),
                        );
                        ui.label(&snip.expansion);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Delete").clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    });
                    ui.separator();
                }
            });
        if let Some(idx) = remove_idx {
            self.config.snippets.remove(idx);
            self.persist();
        }
    }

    fn render_main(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.active_tab, Tab::Dictate, "Dictate");
            ui.selectable_value(&mut self.active_tab, Tab::ModelsByok, "Models & BYOK");
            ui.selectable_value(
                &mut self.active_tab,
                Tab::Dictionary,
                "Dictionary & Snippets",
            );
            ui.selectable_value(&mut self.active_tab, Tab::History, "History");
            ui.selectable_value(&mut self.active_tab, Tab::Settings, "Settings");
        });
        ui.separator();
        ui.add_space(8.0);

        match self.active_tab {
            Tab::Dictate => self.render_dictate_tab(ctx, ui, tokens),
            Tab::ModelsByok => self.render_models_tab(ctx, ui, tokens),
            Tab::Dictionary => {
                ui.label(RichText::new("Custom Dictionary").strong());
                self.render_dictionary_editor(ui, tokens);
                ui.add_space(12.0);
                ui.label(RichText::new("Dynamic Snippets").strong());
                self.render_snippets_editor(ui, tokens);
            }
            Tab::History => self.render_history_tab(ctx, ui, tokens),
            Tab::Settings => self.render_settings_tab(ctx, ui, tokens),
        }
    }

    fn render_dictate_tab(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        let mode_label = match self.config.transcription_mode {
            TranscriptionMode::LocalUltraLight => format!("Local ({})", self.config.local_model_id),
            TranscriptionMode::ByokCloud => {
                format!(
                    "BYOK ({}:{})",
                    self.config.stt_provider_id, self.config.stt_model_id
                )
            }
        };
        let hotkey_mode_label = match self.config.hotkey_mode {
            HotkeyMode::HoldToTalk => "Hold to Talk",
            HotkeyMode::TapToToggle => "Tap to Toggle",
        };
        ui.label(
            RichText::new(format!(
                "Engine: {mode_label} | Hotkey: {} ({hotkey_mode_label}) | Auto-unload: {}s",
                self.config.hotkey, self.config.idle_unload_secs
            ))
            .color(tokens.muted)
            .monospace(),
        );
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            match self.phase {
                DictationPhase::Idle => {
                    if ui.add(primary_button("Start Dictation", tokens)).clicked() {
                        self.start_recording(ctx);
                    }
                }
                DictationPhase::Recording => {
                    if ui.add(primary_button("Stop & Paste", tokens)).clicked() {
                        self.finish_recording(ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        self.cancel_recording();
                    }
                }
                DictationPhase::Transcribing => {
                    ui.add_enabled(false, primary_button("Transcribing...", tokens));
                }
            }
            if self.phase == DictationPhase::Recording {
                paint_waveform(ui, &self.wave_history, tokens, egui::vec2(140.0, 28.0));
                let secs = self
                    .record_started_at
                    .map(|t| t.elapsed().as_secs_f32())
                    .unwrap_or(0.0);
                ui.label(RichText::new(format!("{secs:.1}s")).monospace());
            }
        });

        ui.add_space(16.0);
        let latest_opt = self.history.iter().next().cloned();
        if let Some(latest) = latest_opt {
            let mut copy_clicked = false;
            let mut retry_clicked = false;
            card_frame(tokens).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Latest | {} | {}",
                            latest.timestamp, latest.engine_label
                        ))
                        .color(tokens.muted)
                        .monospace(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Paste (1.5s)").clicked() {
                            retry_clicked = true;
                        }
                        if ui.button("Copy").clicked() {
                            copy_clicked = true;
                        }
                    });
                });
                ui.add_space(4.0);
                ui.label(&latest.final_text);
            });
            if copy_clicked {
                self.copy_entry(&latest.final_text);
            }
            if retry_clicked {
                self.retry_history_paste(ctx, latest.id);
            }
        } else {
            ui.label(
                RichText::new(
                    "No dictations yet in this session. Press your hotkey or Start Dictation.",
                )
                .color(tokens.muted),
            );
        }
    }

    fn render_models_tab(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        ScrollArea::vertical().show(ui, |ui| {
            ui.label(RichText::new("Engine Mode").strong());
            ui.radio_value(
                &mut self.config.transcription_mode,
                TranscriptionMode::LocalUltraLight,
                "Local Ultra-Light (Quantized Whisper Q5_1)",
            );
            ui.radio_value(
                &mut self.config.transcription_mode,
                TranscriptionMode::ByokCloud,
                "BYOK Cloud STT (Zero local weights loaded)",
            );
            ui.add_space(8.0);
            self.render_local_model_section(ctx, ui, tokens);
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);
            ui.checkbox(
                &mut self.config.assistant_enabled,
                "Enable AI Cleanup & Assistant (BYOK)",
            );
            self.render_byok_dropdowns(ui, tokens);
            ui.add_space(12.0);
            if ui
                .add(primary_button("Save Provider Settings", tokens))
                .clicked()
            {
                if let Err(err) = self.validate_custom_urls() {
                    self.set_status(BannerTone::Error, err);
                } else if self.persist() {
                    self.set_status(BannerTone::Info, "Saved provider settings to config.toml.");
                }
            }
        });
    }

    fn validate_custom_urls(&self) -> Result<(), String> {
        let stt = find_provider(STT_PROVIDERS, &self.config.stt_provider_id);
        if stt.supports_custom_url
            && (self.config.transcription_mode == TranscriptionMode::ByokCloud
                || !self.config.stt_custom_base_url.trim().is_empty())
        {
            validate_endpoint_url(&self.config.stt_custom_base_url)?;
        }
        let asst = find_provider(ASSISTANT_PROVIDERS, &self.config.assistant_provider_id);
        if asst.supports_custom_url
            && (self.config.assistant_enabled
                || !self.config.assistant_custom_base_url.trim().is_empty())
        {
            validate_endpoint_url(&self.config.assistant_custom_base_url)?;
        }
        Ok(())
    }

    fn render_history_tab(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        let items: Vec<HistoryItem> = self.history.iter().cloned().collect();
        if items.is_empty() {
            ui.label(RichText::new("Zero-Lost-Text history is empty.").color(tokens.muted));
            return;
        }
        let mut copy_req: Option<String> = None;
        let mut retry_req: Option<u64> = None;

        ScrollArea::vertical().show(ui, |ui| {
            for entry in &items {
                card_frame(tokens).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let paste_tag = if entry.paste_succeeded {
                            ("Pasted", tokens.success)
                        } else {
                            ("Not pasted", tokens.warning)
                        };
                        ui.label(
                            RichText::new(format!("{} | {}", entry.timestamp, entry.engine_label))
                                .color(tokens.muted)
                                .monospace(),
                        );
                        ui.label(RichText::new(paste_tag.0).color(paste_tag.1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Paste (1.5s)").clicked() {
                                retry_req = Some(entry.id);
                            }
                            if ui.button("Copy").clicked() {
                                copy_req = Some(entry.final_text.clone());
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(&entry.final_text);
                    if entry.raw_text != entry.final_text {
                        ui.label(
                            RichText::new(format!("Raw: {}", entry.raw_text)).color(tokens.muted),
                        );
                    }
                    if let Some(ref note) = entry.status_note {
                        ui.label(RichText::new(note).color(tokens.warning));
                    }
                });
                ui.add_space(8.0);
            }
        });

        if let Some(text) = copy_req {
            self.copy_entry(&text);
        }
        if let Some(id) = retry_req {
            self.retry_history_paste(ctx, id);
        }
    }

    fn copy_entry(&mut self, text: &str) {
        match copy_to_clipboard(text) {
            Ok(()) => self.set_status(BannerTone::Info, "Copied transcript to clipboard."),
            Err(err) => self.set_status(BannerTone::Error, err),
        }
    }

    fn retry_history_paste(&mut self, ctx: &Context, id: u64) {
        let Some(text) = self.history.get(id).map(|h| h.final_text.clone()) else {
            return;
        };
        self.set_status(
            BannerTone::Active,
            "Switch to target app — pasting in 1.5s...",
        );
        self.spawn_paste_job(ctx, id, text, 1500);
    }

    fn render_settings_tab(&mut self, ctx: &Context, ui: &mut egui::Ui, tokens: ThemeTokens) {
        self.render_hotkey_controls(ctx, ui);
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        let mut save_now = false;
        save_now |= ui
            .checkbox(&mut self.config.dark_mode, "Midnight Slate Dark Theme")
            .changed();
        save_now |= ui
            .checkbox(
                &mut self.config.restore_clipboard,
                "Restore text clipboard after auto-paste",
            )
            .changed();
        save_now |= ui
            .checkbox(
                &mut self.config.minimize_to_tray,
                "Minimize to system tray when closing window",
            )
            .changed();

        ui.horizontal(|ui| {
            ui.label("Idle model unload (seconds):");
            let resp = ui.add(DragValue::new(&mut self.config.idle_unload_secs).range(10..=600));
            save_now |= resp.drag_stopped() || resp.lost_focus();
        });
        ui.horizontal(|ui| {
            ui.label("Clipboard restore delay (ms):");
            let resp = ui.add(DragValue::new(&mut self.config.paste_delay_ms).range(0..=500));
            save_now |= resp.drag_stopped() || resp.lost_focus();
        });
        ui.horizontal(|ui| {
            ui.label("VAD RMS threshold:");
            let resp = ui.add(
                DragValue::new(&mut self.config.vad_threshold)
                    .speed(0.001)
                    .range(0.002..=0.15),
            );
            save_now |= resp.drag_stopped() || resp.lost_focus();
        });
        if save_now {
            self.persist();
        }

        let sys_ram = match self.ram_snapshot {
            Some(snap) => format!("System RAM: {} MB", snap.total_ram_mb),
            None => "System RAM: n/a".to_string(),
        };
        ui.add_space(12.0);
        ui.label(
            RichText::new(format!(
                "RAM ceiling: <= {} MB | {sys_ram} | Config: {}",
                self.config.max_ram_mb,
                self.config_path.display()
            ))
            .color(tokens.muted)
            .monospace(),
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Re-run Setup Walkthrough").clicked() {
                self.config.onboarding_complete = false;
                self.walkthrough_step = 0;
                self.persist();
            }
            if ui.button("Quit WhisperLite").clicked() {
                self.allow_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

fn execute_transcription_job(
    samples: Vec<f32>,
    cfg: AppConfig,
    models_dir: PathBuf,
    engine: Arc<Mutex<LocalWhisperEngine>>,
    ram_snapshot: Option<MemorySnapshot>,
) -> WorkerEvent {
    let start = Instant::now();
    let (engine_label, stt_res) = match cfg.transcription_mode {
        TranscriptionMode::LocalUltraLight => {
            let path = local_model_path(&models_dir, &cfg.local_model_id);
            let hint = build_dictionary_hint(&cfg.dictionary);
            let res = engine
                .lock()
                .map_err(|_| "Local engine lock poisoned.".to_string())
                .and_then(|mut guard| {
                    guard.transcribe(
                        &samples,
                        &cfg.local_model_id,
                        &path,
                        cfg.max_ram_mb,
                        &hint,
                        ram_snapshot,
                    )
                });
            (cfg.local_model_id.clone(), res)
        }
        TranscriptionMode::ByokCloud => {
            let wav = encode_wav_16khz_mono(&samples);
            let label = format!("{}:{}", cfg.stt_provider_id, cfg.stt_model_id);
            let res = transcribe_cloud_stt(
                &cfg.stt_provider_id,
                &cfg.stt_model_id,
                &cfg.stt_custom_base_url,
                &wav,
            );
            (label, res)
        }
    };

    let raw_text = match stt_res {
        Ok(text) => text,
        Err(err) => {
            return WorkerEvent::TranscriptionDone {
                raw_text: String::new(),
                final_text: String::new(),
                engine_label,
                ai_note: None,
                latency_ms: start.elapsed().as_millis() as u64,
                error: Some(err),
            };
        }
    };

    let after_dict = apply_dictionary(&raw_text, &cfg.dictionary);
    let mut notes = Vec::new();
    let clip = if needs_clipboard_for_snippets(&after_dict, &cfg.snippets) {
        match read_clipboard_text() {
            Ok(Some(text)) => text,
            Ok(None) => String::new(),
            Err(err) => {
                notes.push(format!("Clipboard snippet read failed: {err}"));
                String::new()
            }
        }
    } else {
        String::new()
    };
    let cleaned = expand_snippets(&after_dict, &cfg.snippets, &clip);
    let final_text = if cfg.assistant_enabled && cfg.assistant_style != AssistantStyle::Raw {
        match run_assistant_cleanup(
            &cfg.assistant_provider_id,
            &cfg.assistant_model_id,
            &cfg.assistant_custom_base_url,
            cfg.assistant_style,
            &cleaned,
        ) {
            Ok(polished) if !polished.trim().is_empty() => polished,
            Ok(_) => {
                notes.push("AI cleanup returned empty text; kept cleaned transcript.".to_string());
                cleaned
            }
            Err(err) => {
                notes.push(format!("AI cleanup fallback to cleaned text: {err}"));
                cleaned
            }
        }
    } else {
        cleaned
    };

    let ai_note = if notes.is_empty() {
        None
    } else {
        Some(notes.join(" | "))
    };
    WorkerEvent::TranscriptionDone {
        raw_text,
        final_text,
        engine_label,
        ai_note,
        latency_ms: start.elapsed().as_millis() as u64,
        error: None,
    }
}

fn truncate_for_banner(text: &str) -> String {
    if text.chars().count() <= BANNER_MAX_CHARS {
        return text.to_string();
    }
    let prefix: String = text.chars().take(BANNER_MAX_CHARS - 3).collect();
    format!("{prefix}...")
}

fn paint_waveform(
    ui: &mut egui::Ui,
    bars: &[f32; WAVE_BARS],
    tokens: ThemeTokens,
    size: egui::Vec2,
) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    let count = bars.len() as f32;
    let gap = 2.0;
    let bar_w = ((rect.width() - gap * (count - 1.0)) / count).max(2.0);
    for (idx, &level) in bars.iter().enumerate() {
        let clamped = (level * 4.5).clamp(0.12, 1.0);
        let h = rect.height() * clamped;
        let x = rect.left() + idx as f32 * (bar_w + gap);
        let y = rect.center().y - h * 0.5;
        let bar_rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(bar_w, h));
        painter.rect_filled(bar_rect, Rounding::same(1.0), tokens.accent);
    }
}

impl eframe::App for WhisperLiteApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.handle_close_request(ctx);
        self.handle_worker_events(ctx);
        self.tick_background_state(ctx);

        let tokens = apply_theme(ctx, self.config.dark_mode);
        let banner_color = match self.banner_tone {
            BannerTone::Info => tokens.muted,
            BannerTone::Active => tokens.accent,
            BannerTone::Warning => tokens.warning,
            BannerTone::Error => tokens.danger,
        };
        let ram_text = memory::format_ram_readout(self.ram_snapshot, self.config.max_ram_mb);
        let banner_short = truncate_for_banner(&self.status_banner);

        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(banner_short).color(banner_color))
                    .on_hover_text(&self.status_banner);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(ram_text).color(tokens.muted).monospace());
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if !self.config.onboarding_complete {
                self.render_walkthrough(ctx, ui, tokens);
            } else {
                self.render_main(ctx, ui, tokens);
            }
        });

        self.render_floating_pill(ctx, tokens);
    }
}
