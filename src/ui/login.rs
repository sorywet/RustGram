// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl RustGram {
    pub(super) fn login(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width().min(360.0);
        let top = ((ui.available_height()
            - if self.stage == Stage::Qr {
                600.0
            } else {
                500.0
            })
            / 2.0)
            .max(16.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(top);
                ui.set_width(width);
                if self.intro {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(80.0, 80.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), 40.0, theme::ACCENT);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "RG",
                        egui::FontId::proportional(28.0),
                        egui::Color32::WHITE,
                    );
                    ui.add_space(24.0);
                    ui.heading("RustGram");
                    ui.label("Неофициальный клиент Telegram");
                    ui.add_space(24.0);
                    if primary(ui, "Начать общение", self.pending == 0) {
                        self.intro = false;
                        self.focus_login = true;
                    }
                } else {
                    self.login_form(ui);
                }
                if self.pending > 0 {
                    ui.spinner();
                    ui.label("Подключение к Telegram…");
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.add_space(16.0);
                if self.stage == Stage::Setup && ui.link("Настройки приложения").clicked()
                {
                    self.configure = true;
                }
                #[cfg(feature = "telegram-test-api")]
                ui.small("Тестовая сборка · тестовый API Telegram имеет ограничения");
            });
        });
        if self.configure {
            self.api_settings(ui.ctx());
        }
    }

    fn login_form(&mut self, ui: &mut egui::Ui) {
        let active = self.pending == 0;
        if ui
            .add_enabled(active, egui::Button::new("Назад").frame(false))
            .clicked()
        {
            self.error = None;
            if self.stage == Stage::Setup {
                self.intro = true;
            } else if self.stage == Stage::Phone {
                self.submit(Command::Logout);
            } else {
                self.submit(Command::UsePhone);
            }
        }
        ui.add_space(20.0);
        match self.stage {
            Stage::Setup | Stage::Phone => {
                ui.heading("Ваш номер телефона");
                ui.label("Введите номер телефона с кодом страны.");
                ui.add_space(20.0);
                let label = ui.label("Номер телефона");
                let response = ui
                    .add_enabled(
                        active,
                        egui::TextEdit::singleline(&mut *self.phone)
                            .hint_text("+7 999 123 45 67")
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(12, 14)),
                    )
                    .labelled_by(label.id);
                if self.focus_login {
                    response.request_focus();
                    self.focus_login = false;
                }
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                ui.add_space(12.0);
                if primary(ui, "Продолжить", active) || enter && active {
                    self.phone = Zeroizing::new(
                        self.phone
                            .chars()
                            .filter(|c| !c.is_ascii_whitespace() && !matches!(c, '(' | ')' | '-'))
                            .collect(),
                    );
                    match validate_phone(&self.phone) {
                        Ok(()) => self.start_login(Command::Phone(self.phone.clone())),
                        Err(error) => self.error = Some(error.into()),
                    }
                }
                if ui
                    .add_enabled(active, egui::Button::new("Войти по QR-коду").frame(false))
                    .clicked()
                {
                    self.start_login(Command::QrLogin);
                }
            }
            Stage::Code => {
                ui.heading(&*self.phone);
                ui.label("Введите код, полученный в Telegram или SMS.");
                ui.add_space(20.0);
                let label = ui.label("Код подтверждения");
                let response = ui
                    .add_enabled(
                        active,
                        egui::TextEdit::singleline(&mut *self.code)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(12, 14)),
                    )
                    .labelled_by(label.id);
                if self.focus_login {
                    response.request_focus();
                    self.focus_login = false;
                }
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if primary(ui, "Продолжить", active && !self.code.trim().is_empty())
                    || enter && active && !self.code.trim().is_empty()
                {
                    self.error = None;
                    let code = std::mem::replace(&mut self.code, Zeroizing::new(String::new()));
                    self.submit(Command::Code(code));
                }
            }
            Stage::Password => {
                ui.heading("Облачный пароль");
                ui.label("Для вашего аккаунта включена двухэтапная проверка.");
                ui.add_space(20.0);
                let label = ui.label("Пароль");
                let response = ui
                    .add_enabled(
                        active,
                        egui::TextEdit::singleline(&mut *self.password)
                            .password(true)
                            .desired_width(f32::INFINITY)
                            .margin(egui::Margin::symmetric(12, 14)),
                    )
                    .labelled_by(label.id);
                if self.focus_login {
                    response.request_focus();
                    self.focus_login = false;
                }
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if primary(ui, "Продолжить", active && !self.password.is_empty())
                    || enter && active && !self.password.is_empty()
                {
                    self.error = None;
                    let password =
                        std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
                    self.submit(Command::Password(password));
                }
            }
            Stage::Qr => {
                ui.heading("Вход по QR-коду");
                ui.add_space(16.0);
                if let Some(code) = &self.qr {
                    if !code.expired() {
                        code.show(ui);
                    } else {
                        ui.label("Срок действия QR-кода истёк.");
                        if primary(ui, "Обновить QR-код", active) {
                            self.submit(Command::QrLogin);
                        }
                    }
                }
                ui.add_space(16.0);
                ui.label("1. Откройте Telegram на телефоне.");
                ui.label("2. Настройки → Устройства → Подключить устройство.");
                ui.label("3. Отсканируйте этот QR-код и подтвердите вход.");
                if ui
                    .add_enabled(
                        active,
                        egui::Button::new("Войти по номеру телефона").frame(false),
                    )
                    .clicked()
                {
                    self.submit(Command::UsePhone);
                }
            }
            Stage::Ready => {}
        }
    }

    fn start_login(&mut self, command: Command) {
        self.error = None;
        if self.stage == Stage::Setup {
            match Credentials::parse(&self.api_id, &self.api_hash) {
                Ok(credentials) => {
                    if !self.submit(Command::Connect(credentials)) {
                        return;
                    }
                }
                Err(_) => {
                    self.error =
                        Some("Для входа сначала настройте API-данные приложения RustGram.".into());
                    self.configure = true;
                    return;
                }
            }
        }
        self.submit(command);
    }
}

fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(egui::Color32::WHITE))
            .fill(theme::ACCENT)
            .min_size(egui::vec2(ui.available_width(), 48.0)),
    )
    .clicked()
}
