// SPDX-License-Identifier: GPL-3.0-only
use eframe::egui::{self, Color32, FontId, TextStyle};

pub const ACCENT: Color32 = Color32::from_rgb(47, 110, 165);

pub fn apply(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        (
            "Open Sans",
            include_bytes!("../../assets/fonts/OpenSans-Regular.ttf").as_slice(),
        ),
        (
            "Open Sans Semibold",
            include_bytes!("../../assets/fonts/OpenSans-SemiBold.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), egui::FontData::from_static(bytes).into());
    }
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "Open Sans".into());
    fonts.families.insert(
        egui::FontFamily::Name("semibold".into()),
        vec!["Open Sans Semibold".into()],
    );
    context.set_fonts(fonts);
    context.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 12.0);
        style.spacing.button_padding = egui::vec2(16.0, 12.0);
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(17.0, egui::FontFamily::Name("semibold".into())),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(13.0));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(13.0));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(13.0));
        style.visuals.error_fg_color = Color32::from_rgb(219, 88, 96);
        style.visuals.selection.bg_fill = ACCENT;
        style.visuals.hyperlink_color = Color32::from_rgb(82, 166, 229);
        if style.visuals.dark_mode {
            style.visuals.weak_text_color = Some(Color32::from_rgb(114, 135, 155));
            style.visuals.hyperlink_color = Color32::from_rgb(106, 179, 243);
            style.visuals.panel_fill = Color32::from_rgb(23, 33, 43);
            style.visuals.window_fill = Color32::from_rgb(23, 33, 43);
            style.visuals.extreme_bg_color = Color32::from_rgb(36, 47, 61);
            style.visuals.override_text_color = Some(Color32::from_rgb(245, 245, 245));
        }
    });
}
