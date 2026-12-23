//! Colours and fonts of the HUD look.

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::Arc;

/// The eye of Jarvis, as in the icon.
pub const EYE: Color32 = {
    let [r, g, b] = crate::icon::EYE;
    Color32::from_rgb(r, g, b)
};
pub const ACCENT: Color32 = Color32::from_rgb(80, 215, 255);
pub const DIM: Color32 = Color32::from_rgb(110, 145, 165);
pub const WARN: Color32 = Color32::from_rgb(255, 190, 80);
/// Only for admin rights.
pub const ADMIN: Color32 = Color32::from_rgb(255, 130, 30);
pub const BAD: Color32 = Color32::from_rgb(255, 105, 105);
pub const GOOD: Color32 = Color32::from_rgb(95, 225, 160);
pub const CARD: Color32 = Color32::from_rgb(11, 24, 34);
pub const TEXT: Color32 = Color32::from_rgb(208, 228, 238);
/// Inside fields and bars.
pub const DEEP: Color32 = Color32::from_rgb(3, 8, 12);
const BACK: Color32 = Color32::from_rgb(5, 12, 18);
pub const LINE: Color32 = Color32::from_rgb(28, 66, 84);

/// What all windows of the app have in common.
pub fn window() -> egui::ViewportBuilder {
    static ICON: std::sync::LazyLock<Arc<egui::IconData>> =
        std::sync::LazyLock::new(|| Arc::new(egui::IconData { rgba: crate::icon::rgba(256), width: 256, height: 256 }));
    egui::ViewportBuilder::default()
        .with_app_id("claude-hud")
        .with_icon(ICON.clone())
        .with_min_inner_size([480.0, 300.0])
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_fonts(fonts());
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(9.0, 4.0);
        for size in s.text_styles.values_mut() {
            size.size *= 1.08;
        }
        let mut v = Visuals::dark();
        v.panel_fill = BACK;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = DEEP;
        v.faint_bg_color = CARD;
        v.hyperlink_color = ACCENT;
        v.warn_fg_color = WARN;
        v.error_fg_color = BAD;
        v.selection.bg_fill = Color32::from_rgb(20, 85, 110);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        for (state, fill, line) in [
            (&mut w.inactive, Color32::from_rgb(14, 34, 47), LINE),
            (&mut w.hovered, Color32::from_rgb(20, 52, 70), ACCENT),
            (&mut w.active, Color32::from_rgb(28, 78, 102), ACCENT),
            (&mut w.open, Color32::from_rgb(16, 42, 58), LINE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.0, TEXT);
            state.corner_radius = CornerRadius::same(3);
        }
        s.visuals = v;
    });
}

pub fn terminal_font() -> FontFamily {
    FontFamily::Name("terminal".into())
}

/// Windows' own fonts where they exist; egui's fonts stay behind them for missing characters.
fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let mut add = |family, file: &str, first: bool| {
        if let Ok(bytes) = std::fs::read(format!("C:/Windows/Fonts/{file}")) {
            f.font_data.insert(file.into(), Arc::new(FontData::from_owned(bytes)));
            let list = f.families.entry(family).or_default();
            list.insert(if first { 0 } else { list.len() }, file.into());
        }
    };
    add(FontFamily::Proportional, "segoeui.ttf", true);
    add(FontFamily::Monospace, "consola.ttf", true);
    add(FontFamily::Proportional, "seguisym.ttf", false);
    add(FontFamily::Monospace, "seguisym.ttf", false);
    // The terminal keeps the letters where the font has them: lines and blocks must meet from cell to cell.
    let mut plain = f.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    if let Some(font) = f.font_data.get("consola.ttf").cloned() {
        f.font_data.insert("terminal".into(), font.clone());
        plain.iter_mut().filter(|n| *n == "consola.ttf").for_each(|n| *n = "terminal".into());
        // Elsewhere they stand too high beside normal text.
        let mut lower = (*font).clone();
        lower.tweak.y_offset_factor = 0.16;
        f.font_data.insert("consola.ttf".into(), Arc::new(lower));
    }
    f.families.insert(terminal_font(), plain);
    f
}
