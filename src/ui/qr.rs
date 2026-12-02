// SPDX-License-Identifier: GPL-3.0-only
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32};
use qrcode::{Color, QrCode};

pub(super) struct LoginCode {
    code: QrCode,
    expires: i32,
}

impl LoginCode {
    pub fn new(url: &str, expires: i32) -> Result<Self, qrcode::types::QrError> {
        Ok(Self {
            code: QrCode::new(url.as_bytes())?,
            expires,
        })
    }

    pub fn expired(&self) -> bool {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .is_ok_and(|now| now.as_secs() >= self.expires.max(0) as u64)
    }

    pub fn show(&self, ui: &mut egui::Ui) {
        let modules = self.code.width() + 8;
        let scale = (ui.available_width().min(180.0) / modules as f32)
            .floor()
            .max(1.0);
        let size = modules as f32 * scale;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
        for y in 0..self.code.width() {
            for x in 0..self.code.width() {
                if self.code[(x, y)] == Color::Dark {
                    let position =
                        rect.min + egui::vec2((x + 4) as f32 * scale, (y + 4) as f32 * scale);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(position, egui::Vec2::splat(scale)),
                        0.0,
                        Color32::BLACK,
                    );
                }
            }
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
}
