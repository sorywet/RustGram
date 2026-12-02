// SPDX-License-Identifier: GPL-3.0-only
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod auth;
mod backend;
mod countries;
mod model;
mod settings;
mod storage;
mod ui;

fn main() -> eframe::Result {
    eframe::run_native(
        "RustGram",
        eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_app_id("rustgram")
                .with_inner_size([1040.0, 720.0])
                .with_min_inner_size([720.0, 480.0]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(ui::RustGram::new(&cc.egui_ctx)))),
    )
}
