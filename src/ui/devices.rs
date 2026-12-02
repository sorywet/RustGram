// SPDX-License-Identifier: GPL-3.0-only
use super::*;

#[derive(Default)]
pub(super) struct DevicesWindow {
    pub sessions: Option<Vec<DeviceSession>>,
    pub ttl_days: i32,
    pub confirmation: Option<(i64, DeviceAction)>,
}

fn active_label(timestamp: i32) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let elapsed = now.saturating_sub(i64::from(timestamp)).max(0);
    if elapsed < 60 {
        "Только что".into()
    } else if elapsed < 3600 {
        format!("{} мин. назад", elapsed / 60)
    } else if elapsed < 86400 {
        format!("{} ч. назад", elapsed / 3600)
    } else {
        format!("{} дн. назад", elapsed / 86400)
    }
}

impl RustGram {
    pub(super) fn open_devices(&mut self) {
        self.devices = Some(DevicesWindow::default());
        self.error = None;
        self.submit(Command::LoadDevices);
    }

    pub(super) fn devices_window(&mut self, context: &egui::Context) {
        let Some(mut window) = self.devices.take() else {
            return;
        };
        let mut open = true;
        let mut refresh = false;
        let mut manage = None;
        // Structure reference: Telegram Desktop settings/settings.style sessionListItem.
        egui::Window::new("Устройства")
            .open(&mut open)
            .collapsible(false)
            .default_width(420.0)
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Активные сеансы");
                    refresh = ui
                        .add_enabled(self.pending == 0, egui::Button::new("Обновить"))
                        .clicked();
                });
                if let Some(sessions) = &window.sessions {
                    ui.weak(format!(
                        "Автозавершение неактивных сессий: {} дн.",
                        window.ttl_days
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(380.0)
                        .show(ui, |ui| {
                            for session in sessions {
                                ui.separator();
                                ui.label(
                                    RichText::new(if session.current {
                                        "Текущее устройство"
                                    } else {
                                        &session.name
                                    })
                                    .strong(),
                                );
                                ui.label(&session.app);
                                ui.weak(format!("{} · {}", session.system, session.location));
                                ui.weak(active_label(session.last_active));
                                if !session.current {
                                    ui.horizontal(|ui| {
                                        if session.unconfirmed
                                            && ui
                                                .add_enabled(
                                                    self.pending == 0,
                                                    egui::Button::new("Это я"),
                                                )
                                                .clicked()
                                        {
                                            window.confirmation =
                                                Some((session.hash, DeviceAction::Confirm));
                                        }
                                        if ui
                                            .add_enabled(
                                                self.pending == 0,
                                                egui::Button::new("Завершить сеанс"),
                                            )
                                            .clicked()
                                        {
                                            window.confirmation =
                                                Some((session.hash, DeviceAction::Revoke));
                                        }
                                    });
                                }
                            }
                        });
                    if let Some((hash, action)) = window.confirmation
                        && let Some(session) = sessions
                            .iter()
                            .find(|session| session.hash == hash && !session.current)
                    {
                        ui.separator();
                        ui.label(match action {
                            DeviceAction::Confirm => {
                                format!("Подтвердить, что вход с «{}» выполнен вами?", session.name)
                            }
                            DeviceAction::Revoke => {
                                format!("Завершить вход на устройстве «{}»?", session.name)
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(self.pending == 0, egui::Button::new("Подтвердить"))
                                .clicked()
                            {
                                manage = Some((hash, action));
                            }
                            if ui.button("Отмена").clicked() {
                                window.confirmation = None;
                            }
                        });
                    }
                } else {
                    ui.label("Список ещё не получен или изменился. Обновите его.");
                }
            });
        if let Some((hash, action)) = manage {
            self.error = None;
            self.submit(Command::ManageDevice { hash, action });
        } else if refresh {
            self.error = None;
            window.confirmation = None;
            self.submit(Command::LoadDevices);
        }
        if open {
            self.devices = Some(window);
        }
    }
}
