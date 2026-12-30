//! Visual identity of Horizon Launcher: palette, bundled Vietnamese typeface and shared widgets.

use crate::models::{Settings, is_hex_color};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, RichText,
    Stroke, TextStyle,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub input_bg: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
}

impl Palette {
    pub fn accent_soft(&self) -> Color32 {
        self.accent
            .gamma_multiply(if self.dark { 0.22 } else { 0.14 })
    }
}

pub fn parse_hex_color(hex: &str) -> Color32 {
    if !is_hex_color(hex) {
        return Color32::from_rgb(124, 92, 255);
    }
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(124);
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(92);
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(255);
    Color32::from_rgb(r, g, b)
}

pub fn palette(settings: &Settings) -> Palette {
    let accent = parse_hex_color(&settings.accent);
    let dark = settings.theme != "light";
    let luminance =
        0.299 * accent.r() as f32 + 0.587 * accent.g() as f32 + 0.114 * accent.b() as f32;
    let on_accent = if luminance > 165.0 {
        Color32::from_rgb(16, 19, 28)
    } else {
        Color32::WHITE
    };
    if dark {
        Palette {
            dark,
            bg: Color32::from_rgb(13, 15, 22),
            panel: Color32::from_rgb(19, 22, 32),
            card: Color32::from_rgb(25, 29, 42),
            card_hover: Color32::from_rgb(33, 38, 55),
            border: Color32::from_rgb(43, 50, 70),
            text: Color32::from_rgb(240, 243, 250),
            muted: Color32::from_rgb(148, 159, 184),
            accent,
            on_accent,
            input_bg: Color32::from_rgb(15, 18, 27),
            danger: Color32::from_rgb(248, 113, 113),
            success: Color32::from_rgb(74, 222, 128),
            warning: Color32::from_rgb(251, 191, 36),
        }
    } else {
        Palette {
            dark,
            bg: Color32::from_rgb(243, 245, 251),
            panel: Color32::from_rgb(255, 255, 255),
            card: Color32::from_rgb(255, 255, 255),
            card_hover: Color32::from_rgb(244, 247, 255),
            border: Color32::from_rgb(219, 225, 238),
            text: Color32::from_rgb(20, 25, 38),
            muted: Color32::from_rgb(93, 104, 128),
            accent,
            on_accent,
            input_bg: Color32::from_rgb(248, 250, 253),
            danger: Color32::from_rgb(203, 52, 52),
            success: Color32::from_rgb(21, 128, 61),
            warning: Color32::from_rgb(180, 83, 9),
        }
    }
}

pub fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(FontFamily::Name("Bold".into()))
}

pub fn semibold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(FontFamily::Name("SemiBold".into()))
}

/// Loads the bundled Be Vietnam Pro faces (SIL OFL) so Vietnamese text renders cleanly everywhere.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "BeVietnamPro".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/BeVietnamPro-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "BeVietnamPro-SemiBold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/BeVietnamPro-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "BeVietnamPro-Bold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/BeVietnamPro-Bold.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "BeVietnamPro".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("BeVietnamPro".to_owned());
    fonts.families.insert(
        FontFamily::Name("Bold".into()),
        vec!["BeVietnamPro-Bold".to_owned(), "BeVietnamPro".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name("SemiBold".into()),
        vec![
            "BeVietnamPro-SemiBold".to_owned(),
            "BeVietnamPro".to_owned(),
        ],
    );
    ctx.set_fonts(fonts);
}

pub fn apply_style(ctx: &egui::Context, p: &Palette) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.override_text_color = Some(p.text);
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.panel;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.extreme_bg_color = p.input_bg;
    visuals.faint_bg_color = p.card;
    visuals.code_bg_color = p.card;
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.menu_corner_radius = CornerRadius::same(12);

    visuals.widgets.noninteractive.bg_fill = p.panel;
    visuals.widgets.noninteractive.weak_bg_fill = p.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = p.card;
    visuals.widgets.inactive.weak_bg_fill = p.card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);

    visuals.widgets.hovered.bg_fill = p.card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, p.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, p.on_accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);

    visuals.widgets.open.bg_fill = p.card_hover;
    visuals.widgets.open.weak_bg_fill = p.card_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);

    visuals.selection.bg_fill = p.accent.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, p.text);
    style.visuals = visuals;

    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.window_margin = Margin::same(16);

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(23.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(13.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

pub fn card(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(16))
}

pub fn soft_card(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.accent_soft())
        .stroke(Stroke::new(1.0, p.accent.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(18))
}

pub fn accent_button(p: &Palette, text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text.into())
            .family(FontFamily::Name("Bold".into()))
            .color(p.on_accent),
    )
    .fill(p.accent)
    .stroke(Stroke::new(1.0, p.accent))
    .corner_radius(CornerRadius::same(11))
}

pub fn danger_button(p: &Palette, text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(p.danger))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
}

pub fn pill(ui: &mut egui::Ui, p: &Palette, text: &str, color: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(if p.dark {
                color
            } else {
                color.gamma_multiply(0.85)
            }));
        })
        .response
}

pub fn page_header(ui: &mut egui::Ui, p: &Palette, title: &str, subtitle: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title)
            .family(FontFamily::Name("Bold".into()))
            .size(26.0),
    );
    if !subtitle.is_empty() {
        ui.label(RichText::new(subtitle).size(13.0).color(p.muted));
    }
    ui.add_space(6.0);
}

pub fn section_label(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .family(FontFamily::Name("SemiBold".into()))
            .size(11.5)
            .color(p.muted),
    );
    ui.add_space(2.0);
}

pub fn avatar(ui: &mut egui::Ui, color: Color32, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, color);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        crate::util::initials(name),
        FontId::new(size * 0.36, FontFamily::Name("Bold".into())),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_parse_and_fall_back() {
        assert_eq!(parse_hex_color("FF8800"), Color32::from_rgb(255, 136, 0));
        assert_eq!(parse_hex_color("nope"), Color32::from_rgb(124, 92, 255));
    }

    #[test]
    fn light_and_dark_palettes_contrast_with_text() {
        let dark = palette(&Settings::default());
        assert!(dark.dark);
        let light = palette(&Settings {
            theme: "light".into(),
            accent: "FDE047".into(),
            ..Default::default()
        });
        assert!(!light.dark);
        assert_ne!(light.accent, dark.accent);
        // A bright accent gets dark text on top.
        assert!(light.on_accent.r() < 80);
    }
}
