//! Atelier v3.1 Design Tokens (OPERATE Mode) for WhisperLite.
//! Default Light: Gallery Stone (60-30-10 neutral canvas + crisp ink).
//! Optional Dark: Midnight Slate (lightness-elevated surfaces, zero drop shadows).

use egui::{Button, Color32, RichText, Rounding, Stroke, Style, Visuals};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeTokens {
    pub bg: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_ink: Color32,
    pub border: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

/// Midnight Slate (Atelier v3.1) — Optional Dark Mode.
pub const MIDNIGHT_SLATE: ThemeTokens = ThemeTokens {
    bg: Color32::from_rgb(0x11, 0x13, 0x18),       // #111318
    surface: Color32::from_rgb(0x19, 0x1C, 0x24),  // #191C24
    elevated: Color32::from_rgb(0x22, 0x26, 0x31), // #222631
    ink: Color32::from_rgb(0xEC, 0xEE, 0xF2),      // #ECEEF2
    muted: Color32::from_rgb(0x9C, 0xA3, 0xAF),    // #9CA3AF
    accent: Color32::from_rgb(0x38, 0xBD, 0xF8),   // #38BDF8
    accent_ink: Color32::from_rgb(0x0B, 0x11, 0x1A),
    border: Color32::from_rgb(0x2C, 0x31, 0x3D), // #2C313D
    success: Color32::from_rgb(0x34, 0xD3, 0x99),
    warning: Color32::from_rgb(0xFB, 0xBF, 0x24),
    danger: Color32::from_rgb(0xF8, 0x71, 0x71),
};

/// Gallery Stone (Atelier v3.1) — Default Archival Light Mode.
pub const GALLERY_STONE: ThemeTokens = ThemeTokens {
    bg: Color32::from_rgb(0xF7, 0xF7, 0xF5),       // #F7F7F5
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),  // #FFFFFF
    elevated: Color32::from_rgb(0xF0, 0xF1, 0xEE), // #F0F1EE
    ink: Color32::from_rgb(0x14, 0x15, 0x18),      // #141518
    muted: Color32::from_rgb(0x52, 0x56, 0x60),    // #525660
    accent: Color32::from_rgb(0x1D, 0x4E, 0xD8),   // #1D4ED8
    accent_ink: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    border: Color32::from_rgb(0xDC, 0xDF, 0xE4), // #DCDFE4
    success: Color32::from_rgb(0x16, 0x65, 0x34),
    warning: Color32::from_rgb(0xB4, 0x53, 0x09),
    danger: Color32::from_rgb(0xB9, 0x1C, 0x1C),
};

pub fn apply_theme(ctx: &egui::Context, dark_mode: bool) -> ThemeTokens {
    let tokens = if dark_mode {
        MIDNIGHT_SLATE
    } else {
        GALLERY_STONE
    };
    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = tokens.bg;
    visuals.window_fill = tokens.surface;
    visuals.extreme_bg_color = tokens.elevated;
    visuals.faint_bg_color = tokens.surface;
    visuals.override_text_color = None;
    visuals.window_stroke = Stroke::new(1.0_f32, tokens.border);
    visuals.window_rounding = Rounding::same(6.0);
    visuals.selection.bg_fill = tokens.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, tokens.accent_ink);

    visuals.widgets.noninteractive.bg_fill = tokens.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, tokens.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, tokens.ink);
    visuals.widgets.noninteractive.rounding = Rounding::same(4.0);

    visuals.widgets.inactive.bg_fill = tokens.elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, tokens.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, tokens.ink);
    visuals.widgets.inactive.rounding = Rounding::same(4.0);

    visuals.widgets.hovered.bg_fill = tokens.elevated;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, tokens.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, tokens.ink);
    visuals.widgets.hovered.rounding = Rounding::same(4.0);

    visuals.widgets.active.bg_fill = tokens.elevated;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, tokens.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, tokens.ink);
    visuals.widgets.active.rounding = Rounding::same(4.0);

    let mut style = Style {
        visuals,
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.window_margin = egui::Margin::same(16.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    ctx.set_style(style);
    tokens
}

pub fn primary_button(label: &str, tokens: ThemeTokens) -> Button<'static> {
    Button::new(
        RichText::new(label.to_owned())
            .color(tokens.accent_ink)
            .strong(),
    )
    .fill(tokens.accent)
    .stroke(Stroke::new(1.0_f32, tokens.accent))
    .rounding(Rounding::same(4.0))
}

pub fn card_frame(tokens: ThemeTokens) -> egui::Frame {
    egui::Frame::none()
        .fill(tokens.surface)
        .stroke(Stroke::new(1.0_f32, tokens.border))
        .rounding(Rounding::same(4.0))
        .inner_margin(egui::Margin::same(12.0))
}
