// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl RustGram {
    pub(super) fn api_settings(&mut self, context: &egui::Context) {
        let mut open = true;
        egui::Window::new("Настройки приложения")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(context, |ui| {
                ui.label(
                    "API-данные приложения RustGram из my.telegram.org → API development tools",
                );
                ui.label("Эта настройка нужна разработчику сборки один раз.");
                let label = ui.label("api_id");
                ui.text_edit_singleline(&mut self.api_id)
                    .labelled_by(label.id);
                let label = ui.label("api_hash");
                ui.add(egui::TextEdit::singleline(&mut *self.api_hash).password(true))
                    .labelled_by(label.id);
                if ui.button("Сохранить").clicked() {
                    match Credentials::parse(&self.api_id, &self.api_hash)
                        .map_err(anyhow::Error::msg)
                        .and_then(|credentials| crate::settings::save(&credentials))
                    {
                        Ok(()) => {
                            self.configure = false;
                            self.error = None;
                            self.intro = false;
                            self.focus_login = true;
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            });
        self.configure &= open;
    }
}
