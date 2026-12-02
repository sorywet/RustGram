// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl RustGram {
    pub(super) fn login(&mut self, ui: &mut egui::Ui) {
        ui.heading("RustGram");
        ui.label("Неофициальный клиент, использующий Telegram API");
        ui.label("Экспериментальная сборка: личные чаты, группы и текстовые сообщения");
        ui.add_space(16.0);
        ui.add_enabled_ui(self.pending == 0, |ui| {
            match self.stage {
                Stage::Setup => {
                    ui.label("Сборка для разработчика: API-данные приложения RustGram из my.telegram.org → API development tools");
                    let label = ui.label("api_id");
                    ui.text_edit_singleline(&mut self.api_id).labelled_by(label.id);
                    let label = ui.label("api_hash");
                    ui.add(egui::TextEdit::singleline(&mut *self.api_hash).password(true)).labelled_by(label.id);
                    ui.label("Данные приложения не сохраняются. Сессия входа хранится локально.");
                    if ui.button("Подключиться к Telegram").clicked() {
                        match Credentials::parse(&self.api_id, &self.api_hash) {
                            Ok(credentials) => { self.error = None; self.submit(Command::Connect(credentials)); }
                            Err(error) => self.error = Some(error.into()),
                        }
                    }
                }
                Stage::Phone => {
                    let label = ui.label("Номер телефона с кодом страны");
                    ui.add(egui::TextEdit::singleline(&mut *self.phone).hint_text("+79991234567")).labelled_by(label.id);
                    if ui.button("Получить код").clicked() {
                        match validate_phone(&self.phone) {
                            Ok(()) => { self.error = None; self.submit(Command::Phone(self.phone.clone())); }
                            Err(error) => self.error = Some(error.into()),
                        }
                    }
                }
                Stage::Code => {
                    let label = ui.label("Код из Telegram или SMS");
                    ui.add(egui::TextEdit::singleline(&mut *self.code).password(true)).labelled_by(label.id);
                    if ui.button("Войти").clicked() && !self.code.trim().is_empty() {
                        self.error = None;
                        let code = std::mem::replace(&mut self.code, Zeroizing::new(String::new()));
                        self.submit(Command::Code(code));
                    }
                }
                Stage::Password => {
                    let label = ui.label("Пароль двухэтапной проверки");
                    ui.add(egui::TextEdit::singleline(&mut *self.password).password(true)).labelled_by(label.id);
                    if ui.button("Подтвердить пароль").clicked() && !self.password.is_empty() {
                        self.error = None;
                        let password = std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
                        self.submit(Command::Password(password));
                    }
                }
                Stage::Ready => {}
            }
            if self.stage != Stage::Setup && ui.button("Отменить вход").clicked() {
                self.submit(Command::Logout);
            }
        });
    }
}
