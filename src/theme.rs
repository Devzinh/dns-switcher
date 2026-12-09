//! Design tokens and widget styling. DESIGN.md explains each value.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Rounding, Stroke};

pub const SURFACE: Color32 = Color32::from_rgb(0x16, 0x19, 0x1e);
pub const SURFACE_RAISED: Color32 = Color32::from_rgb(0x1c, 0x20, 0x26);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x23, 0x28, 0x30);
pub const SURFACE_SELECTED: Color32 = Color32::from_rgb(0x26, 0x2d, 0x36);
pub const LINE: Color32 = Color32::from_rgb(0x2b, 0x31, 0x3a);

pub const TEXT: Color32 = Color32::from_rgb(0xe3, 0xe6, 0xea);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x9a, 0xa3, 0xae);
pub const TEXT_TERTIARY: Color32 = Color32::from_rgb(0x68, 0x71, 0x7d);

pub const ACCENT: Color32 = Color32::from_rgb(0x26, 0x75, 0x47);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x22, 0x69, 0x3f);
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(0x1d, 0x5a, 0x36);
pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0x6c, 0xc0, 0x8d);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0xf2, 0xf5, 0xf3);
pub const WARN: Color32 = Color32::from_rgb(0xc9, 0xa1, 0x5a);
pub const DANGER: Color32 = Color32::from_rgb(0xd9, 0x78, 0x6f);

pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_PAGE: f32 = 20.0;
pub const SPACE_6: f32 = 24.0;

pub const ROW_HEIGHT: f32 = 40.0;
pub const CARD_HEIGHT: f32 = 56.0;
pub const CONTROL_HEIGHT: f32 = 32.0;
pub const BUTTON_HEIGHT: f32 = 36.0;
pub const RADIUS: f32 = 8.0;
pub const RADIUS_SMALL: f32 = 6.0;

pub const SIZE_BODY: f32 = 13.5;
pub const SIZE_SECONDARY: f32 = 12.5;
pub const SIZE_HEADER: f32 = 12.0;
pub const SIZE_MONO: f32 = 12.5;
pub const SIZE_MONO_TABLE: f32 = 12.0;
pub const SIZE_FIGURE: f32 = 15.0;

pub const MOTION_FAST: f32 = 0.12;
pub const MOTION: f32 = 0.2;
pub const MOTION_REVEAL: f32 = 1.4;

const SEMIBOLD: &str = "semibold";
static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

pub fn reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Relaxed)
}

/// A duration, or one frame when the user turned animations off in Windows.
pub fn motion(secs: f32) -> f32 {
    if reduced_motion() {
        0.001
    } else {
        secs
    }
}

#[cfg(windows)]
fn system_animations_off() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on: i32 = 1;
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    ok != 0 && on == 0
}

#[cfg(not(windows))]
fn system_animations_off() -> bool {
    false
}

pub fn install(ctx: &egui::Context) {
    REDUCED_MOTION.store(system_animations_off(), Ordering::Relaxed);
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
    style.spacing.item_spacing = egui::vec2(SPACE_2, SPACE_2);
    style.spacing.button_padding = egui::vec2(SPACE_3, 7.0);
    style.spacing.interact_size.y = CONTROL_HEIGHT;
    style.animation_time = motion(MOTION);
    style.text_styles.insert(egui::TextStyle::Body, FontId::proportional(SIZE_BODY));
    style.text_styles.insert(egui::TextStyle::Button, FontId::proportional(SIZE_BODY));
    style.text_styles.insert(egui::TextStyle::Small, FontId::proportional(SIZE_HEADER));
    style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(SIZE_MONO));
    style.text_styles.insert(egui::TextStyle::Heading, FontId::new(16.0, semibold()));

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = SURFACE;
    v.window_fill = SURFACE_RAISED;
    v.window_stroke = Stroke::new(1.0_f32, LINE);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.window_rounding = Rounding::same(RADIUS);
    v.menu_rounding = Rounding::same(RADIUS);
    v.extreme_bg_color = SURFACE;
    v.faint_bg_color = SURFACE_RAISED;
    v.code_bg_color = SURFACE_HOVER;
    v.hyperlink_color = ACCENT_TEXT;
    v.warn_fg_color = WARN;
    v.error_fg_color = DANGER;
    v.selection.bg_fill = SURFACE_SELECTED;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_TEXT);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE_RAISED;
    w.noninteractive.weak_bg_fill = SURFACE_RAISED;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    for (state, fill, stroke) in [
        (&mut w.inactive, SURFACE_RAISED, LINE),
        (&mut w.hovered, SURFACE_HOVER, LINE),
        (&mut w.active, SURFACE_SELECTED, LINE),
        (&mut w.open, SURFACE_HOVER, LINE),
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

pub fn secondary(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).size(size).color(TEXT_SECONDARY)
}

pub fn mono(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).monospace().size(size)
}
