// Colours, fonts, the app icon.

use eframe::egui::{self, Color32, IconData};
use truelossless::engine::Verdict;

pub const BACKGROUND: Color32 = Color32::from_rgb(17, 19, 24);
pub const PANEL: Color32 = Color32::from_rgb(24, 27, 34);
pub const CARD: Color32 = Color32::from_rgb(32, 36, 45);
pub const OUTLINE: Color32 = Color32::from_rgb(52, 58, 70);
const BUTTON: Color32 = Color32::from_rgb(43, 49, 61);
pub const ACCENT: Color32 = Color32::from_rgb(76, 154, 255);
pub const TEXT: Color32 = Color32::from_rgb(222, 226, 234);
pub const MUTED: Color32 = Color32::from_rgb(139, 147, 163);

pub fn verdict_colour(v: Verdict) -> Color32 {
    match v {
        Verdict::Genuine => Color32::from_rgb(63, 185, 112),
        Verdict::Inflated => Color32::from_rgb(70, 190, 214),
        Verdict::Suspect => Color32::from_rgb(222, 165, 48),
        Verdict::Fake => Color32::from_rgb(240, 84, 84),
        Verdict::Unknown => Color32::from_rgb(139, 147, 163),
        Verdict::Error => Color32::from_rgb(176, 120, 230),
    }
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let v = &mut style.visuals;
        v.panel_fill = PANEL;
        v.window_fill = CARD;
        v.extreme_bg_color = BACKGROUND;
        v.faint_bg_color = Color32::from_rgb(28, 31, 39);
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = Color32::from_rgb(38, 66, 108);
        v.selection.stroke.color = TEXT;
        v.widgets.noninteractive.bg_stroke.color = OUTLINE;
        // a shade lighter than CARD, or buttons in the pop ups look like plain text
        v.widgets.inactive.weak_bg_fill = BUTTON;
        v.widgets.inactive.bg_fill = BUTTON;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(46, 52, 65);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(56, 64, 80);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    });
}

// window + taskbar logo. same picture build.rs puts on the exe from assets/icon.ico
pub fn app_icon() -> IconData {
    // baked in at compile time, can only fail if someone swaps in a broken png
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")).unwrap_or_default()
}
