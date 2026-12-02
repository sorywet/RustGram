// SPDX-License-Identifier: GPL-3.0-only
use super::*;

pub(super) struct ProxyEditor {
    locked: bool,
    profiles: crate::settings::ProxyProfiles,
    link: Zeroizing<String>,
}

pub(super) struct ProxyProbe {
    label: String,
    receiver: crate::backend::ProxyProbeReceiver,
}

pub(super) struct ProxyProbeResult {
    label: String,
    result: Result<u128, String>,
}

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
        let mut locked = false;
        let config = match crate::settings::load_proxy() {
            Ok(config) => {
                self.proxy_error = None;
                config
            }
            Err(error) => {
                self.proxy_error = Some(error.to_string());
                locked = true;
                crate::settings::ProxyProfiles::default()
            }
        };
        self.proxy_dialog = Some(ProxyEditor {
            locked,
            profiles: config,
            link: Zeroizing::new(String::new()),
        });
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
        let Some(mut editor) = self.proxy_dialog.take() else {
            return;
        };
        if let Some(mut probe) = self.proxy_probe.take() {
            use tokio::sync::oneshot::error::TryRecvError;
            match probe.receiver.try_recv() {
                Ok(result) => {
                    self.proxy_probe_result = Some(ProxyProbeResult {
                        label: probe.label,
                        result,
                    });
                }
                Err(TryRecvError::Empty) => self.proxy_probe = Some(probe),
                Err(TryRecvError::Closed) => {
                    self.proxy_probe_result = Some(ProxyProbeResult {
                        label: probe.label,
                        result: Err("Проверка прервана.".into()),
                    });
                }
            }
        }
        let api_id = self.api_id.trim().parse::<i32>().ok().filter(|id| *id > 0);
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
                if let Some(probe) = &self.proxy_probe {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Проверка: {}", probe.label));
                    });
                }
                if let Some(probe) = &self.proxy_probe_result {
                    ui.label(format!(
                        "Последний тест введённых параметров: {}",
                        probe.label
                    ));
                    match &probe.result {
                        Ok(ms) => {
                            ui.label(format!("Telegram ответил через прокси за {ms} мс."));
                        }
                        Err(error) => {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    }
                }
                if overridden {
                    ui.label("Прокси задан переменной RUSTGRAM_PROXY. Уберите её при запуске.");
                }
                ui.add_enabled_ui(!overridden && !editor.locked && self.pending == 0, |ui| {
                    let profiles = &mut editor.profiles;
                    ui.checkbox(&mut profiles.enabled, "Использовать прокси");
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for (index, config) in profiles.profiles.iter().enumerate() {
                                let label = format!(
                                    "{}: {}",
                                    config.kind.label(),
                                    config.address().unwrap_or_else(|_| "Новый прокси".into())
                                );
                                ui.selectable_value(&mut profiles.selected, Some(index), label);
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                profiles.profiles.len() < crate::settings::MAX_PROFILES,
                                egui::Button::new("Добавить"),
                            )
                            .clicked()
                        {
                            profiles.selected = Some(profiles.profiles.len());
                            profiles
                                .profiles
                                .push(crate::settings::ProxyConfig::default());
                        }
                        if ui
                            .add_enabled(profiles.selected.is_some(), egui::Button::new("Удалить"))
                            .clicked()
                            && let Some(index) = profiles.selected.take()
                        {
                            profiles.profiles.remove(index);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut *editor.link)
                                .password(true)
                                .hint_text("Ссылка прокси"),
                        );
                        if ui
                            .add_enabled(
                                profiles.profiles.len() < crate::settings::MAX_PROFILES,
                                egui::Button::new("Импорт"),
                            )
                            .clicked()
                        {
                            match crate::settings::ProxyConfig::from_link(&editor.link) {
                                Ok(config) => {
                                    profiles.selected = Some(profiles.profiles.len());
                                    profiles.profiles.push(config);
                                    editor.link.zeroize();
                                    self.proxy_error = None;
                                }
                                Err(error) => self.proxy_error = Some(error.to_string()),
                            }
                        }
                    });
                    if let Some(config) = profiles
                        .selected
                        .and_then(|index| profiles.profiles.get_mut(index))
                    {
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
                            ui.selectable_value(
                                &mut config.kind,
                                crate::settings::ProxyKind::Https,
                                "HTTPS",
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
                        if ui
                            .add_enabled(
                                self.proxy_probe.is_none() && api_id.is_some(),
                                egui::Button::new("Проверить подключение"),
                            )
                            .clicked()
                            && let Some(api_id) = api_id
                        {
                            match config.endpoint().and_then(|_| config.address()) {
                                Ok(address) => {
                                    self.proxy_error = None;
                                    self.proxy_probe_result = None;
                                    self.proxy_probe = Some(ProxyProbe {
                                        label: format!("{}: {address}", config.kind.label()),
                                        receiver: Backend::probe_proxy(
                                            config.clone(),
                                            api_id,
                                            context.clone(),
                                        ),
                                    });
                                }
                                Err(error) => self.proxy_error = Some(error.to_string()),
                            }
                        }
                        if api_id.is_none() {
                            ui.weak("Для проверки укажите API ID приложения.");
                        }
                    }
                    ui.weak("Имя сервера требует DNS. MTProxy пока не поддерживается.");
                    if profiles
                        .selected
                        .and_then(|index| profiles.profiles.get(index))
                        .is_some_and(|config| config.kind == crate::settings::ProxyKind::Http)
                    {
                        ui.weak(
                            "HTTP CONNECT без TLS: данные авторизации прокси передаются открыто.",
                        );
                    }
                    if ui.button("Сохранить и переподключиться").clicked()
                    {
                        match crate::settings::save_proxy(profiles) {
                            Ok(()) => {
                                saved = true;
                                self.proxy_error = None;
                            }
                            Err(error) => self.proxy_error = Some(error.to_string()),
                        }
                    }
                });
                if editor.locked {
                    ui.weak("Сохранение заблокировано, пока старые настройки недоступны. Разблокируйте хранилище и заново откройте настройки.");
                }
                if let Some(error) = &self.proxy_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
        if saved {
            if self.stage == Stage::Setup {
                if self.account_identity.is_some() {
                    self.reconnect_attempt = 0;
                    if !self.resume_session() {
                        self.schedule_reconnect();
                    }
                } else {
                    self.connect_after_proxy_change();
                }
            } else {
                self.error = None;
                self.submit(Command::Reconnect);
            }
        } else if open {
            self.proxy_dialog = Some(editor);
        }
    }
}
