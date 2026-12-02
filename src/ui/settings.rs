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
                ui.label("Настройка разработчика: один раз для всего приложения. Пользователям регистрировать API не потребуется.");
                let label = ui.label("api_id");
                ui.text_edit_singleline(&mut self.api_id)
                    .labelled_by(label.id);
                let label = ui.label("api_hash");
                ui.add(egui::TextEdit::singleline(&mut *self.api_hash).password(true))
                    .labelled_by(label.id);
                if let Some(error) = &self.error { ui.colored_label(ui.visuals().error_fg_color,error); }
                if ui.add_enabled(self.pending == 0,egui::Button::new("Сохранить")).clicked() {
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

impl RustGram {
    pub(super) fn open_proxy_settings(&mut self) {
        let config = match crate::settings::load_proxy() {
            Ok(config) => {
                self.proxy_error = None;
                config
            }
            Err(error) => {
                self.proxy_error = Some(error.to_string());
                crate::settings::ProxyConfig::default()
            }
        };
        self.proxy_dialog = Some(config);
    }

    pub(super) fn connect_after_proxy_change(&mut self) {
        self.intro = false;
        self.focus_login = true;
        self.error = None;
        if let Ok(credentials) = Credentials::parse(&self.api_id, &self.api_hash) {
            self.submit(Command::Connect(credentials));
        }
    }

    pub(super) fn proxy_settings(&mut self, context: &egui::Context) {
        let Some(mut config) = self.proxy_dialog.take() else {
            return;
        };
        let mut open = true;
        let mut saved = false;
        let overridden = std::env::var_os("RUSTGRAM_PROXY").is_some();
        egui::Window::new("Тип подключения")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(context, |ui| {
                ui.label("Прямое соединение или пользовательский прокси");
                if let Some((mode, elapsed_ms)) = self.connection_check {
                    ui.label(format!("Последняя проверка: {mode}, {elapsed_ms} мс"));
                } else {
                    ui.weak("MTProto-соединение ещё не подтверждено.");
                }
                if overridden {
                    ui.label("Прокси задан переменной RUSTGRAM_PROXY. Уберите её при запуске.");
                }
                ui.add_enabled_ui(!overridden && self.pending == 0, |ui| {
                    ui.checkbox(&mut config.enabled, "Использовать прокси");
                    ui.add_enabled_ui(config.enabled, |ui| {
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut config.kind,
                                crate::settings::ProxyKind::Socks5,
                                "SOCKS5",
                            );
                            ui.selectable_value(
                                &mut config.kind,
                                crate::settings::ProxyKind::Http,
                                "HTTP",
                            );
                        });
                        let label = ui.label("Сервер");
                        ui.text_edit_singleline(&mut config.host)
                            .labelled_by(label.id);
                        let label = ui.label("Порт");
                        ui.text_edit_singleline(&mut config.port)
                            .labelled_by(label.id);
                        let label = ui.label("Логин (необязательно)");
                        ui.text_edit_singleline(&mut config.username)
                            .labelled_by(label.id);
                        let label = ui.label("Пароль (необязательно)");
                        ui.add(egui::TextEdit::singleline(&mut *config.password).password(true))
                            .labelled_by(label.id);
                    });
                    ui.weak("Имя сервера требует DNS. MTProxy пока не поддерживается.");
                    if config.kind == crate::settings::ProxyKind::Http {
                        ui.weak(
                            "HTTP CONNECT без TLS: данные авторизации прокси передаются открыто.",
                        );
                    }
                    if ui.button("Сохранить и переподключиться").clicked()
                    {
                        match crate::settings::save_proxy(&config) {
                            Ok(()) => {
                                saved = true;
                                self.proxy_error = None;
                            }
                            Err(error) => self.proxy_error = Some(error.to_string()),
                        }
                    }
                });
                if let Some(error) = &self.proxy_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
        if saved {
            if self.stage == Stage::Setup {
                self.connect_after_proxy_change();
            } else {
                self.error = None;
                self.submit(Command::Reconnect);
            }
        } else if open {
            self.proxy_dialog = Some(config);
        }
    }
}
