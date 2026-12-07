//! Colors, fonts and widget styling. The palette matches `assets/icon.svg`.

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Rounding, Stroke};

pub const BG: Color32 = Color32::from_rgb(0x0d, 0x11, 0x17);
pub const PANEL: Color32 = Color32::from_rgb(0x16, 0x1b, 0x22);
pub const RAISED: Color32 = Color32::from_rgb(0x1c, 0x21, 0x28);
pub const STRIPE: Color32 = Color32::from_rgb(0x18, 0x1e, 0x26);
pub const CONTROL: Color32 = Color32::from_rgb(0x21, 0x26, 0x2d);
pub const BORDER: Color32 = Color32::from_rgb(0x30, 0x36, 0x3d);
pub const DIVIDER: Color32 = Color32::from_rgb(0x21, 0x26, 0x2d);
pub const TEXT: Color32 = Color32::from_rgb(0xf0, 0xf6, 0xfc);
pub const MUTED: Color32 = Color32::from_rgb(0x91, 0x98, 0xa1);
pub const FAINT: Color32 = Color32::from_rgb(0x59, 0x63, 0x6e);
pub const ACCENT: Color32 = Color32::from_rgb(0x3f, 0xb9, 0x50);
pub const PRIMARY: Color32 = Color32::from_rgb(0x1a, 0x7f, 0x37);
pub const PRIMARY_HOVER: Color32 = Color32::from_rgb(0x23, 0x86, 0x36);
pub const WARN: Color32 = Color32::from_rgb(0xd2, 0x99, 0x22);
pub const ERROR: Color32 = Color32::from_rgb(0xf8, 0x51, 0x49);

/// Accent at low opacity, for the selected card and row.
pub fn accent_tint(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(0x3f, 0xb9, 0x50, alpha)
}

pub const RADIUS: f32 = 8.0;
pub const RADIUS_SMALL: f32 = 6.0;

const SEMIBOLD: &str = "semibold";

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("Inter".into(), FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")));
    fonts.font_data.insert("Inter-SemiBold".into(), FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")));
    fonts.font_data.insert("JetBrainsMono".into(), FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")));
    // egui's bundled fonts stay as fallbacks for glyphs these lack (emoji, symbols).
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "Inter".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "JetBrainsMono".into());
    let mut bold = vec!["Inter-SemiBold".to_string()];
    bold.extend(fallback);
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), bold);
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.5));
    style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.5));
    style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
    style.text_styles.insert(egui::TextStyle::Heading, FontId::new(16.0, semibold()));

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_rounding = Rounding::same(RADIUS);
    v.menu_rounding = Rounding::same(RADIUS);
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL;
    v.code_bg_color = RAISED;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARN;
    v.error_fg_color = ERROR;
    v.selection.bg_fill = accent_tint(60);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, DIVIDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    for (state, fill, stroke) in [
        (&mut w.inactive, CONTROL, BORDER),
        (&mut w.hovered, Color32::from_rgb(0x29, 0x2f, 0x37), Color32::from_rgb(0x48, 0x4f, 0x58)),
        (&mut w.active, Color32::from_rgb(0x30, 0x36, 0x3d), Color32::from_rgb(0x59, 0x63, 0x6e)),
        (&mut w.open, CONTROL, BORDER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, stroke);
        state.fg_stroke = Stroke::new(1.0_f32, TEXT);
        state.rounding = Rounding::same(RADIUS_SMALL);
        state.expansion = 0.0;
    }
    ctx.set_style(style);
}

pub fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Semibold text. egui's `.strong()` only brightens the color.
pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).family(semibold()).size(size).color(TEXT)
}

pub fn muted(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).size(size).color(MUTED)
}

pub fn mono(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).monospace().size(size)
}

/// Small uppercase label used for sections and column headers.
pub fn caption(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold()).size(10.5).color(MUTED)
}
