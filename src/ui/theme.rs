// SPDX-License-Identifier: GPL-3.0-only
use eframe::egui::{self, Color32, FontId, TextStyle};

pub const ACCENT: Color32 = Color32::from_rgb(47, 110, 165);

pub fn apply(context: &egui::Context) {
    context.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 12.0);
        style.spacing.button_padding = egui::vec2(16.0, 12.0);
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(24.0));
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(15.0));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(15.0));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(13.0));
        style.visuals.selection.bg_fill = ACCENT;
        style.visuals.hyperlink_color = Color32::from_rgb(82, 166, 229);
        if style.visuals.dark_mode {
            style.visuals.panel_fill = Color32::from_rgb(23, 33, 43);
            style.visuals.window_fill = Color32::from_rgb(23, 33, 43);
            style.visuals.extreme_bg_color = Color32::from_rgb(36, 47, 61);
            style.visuals.override_text_color = Some(Color32::from_rgb(238, 243, 247));
        }
    });
}
