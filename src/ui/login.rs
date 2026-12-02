// SPDX-License-Identifier: GPL-3.0-only
use super::*;

const WIDTH: f32 = 300.0;

impl RustGram {
    pub(super) fn login(&mut self, ui: &mut egui::Ui) {
        let height = ui.available_height();
        let (_, header) = ui.allocate_space(egui::vec2(ui.available_width(), 56.0));
        if !self.intro {
            let response = ui.put(
                egui::Rect::from_min_size(header.min, egui::Vec2::splat(56.0)),
                egui::Button::new("").frame(false),
            );
            let center = response.rect.center();
            let stroke = egui::Stroke::new(1.5, ui.visuals().weak_text_color());
            ui.painter().line_segment(
                [center - egui::vec2(7.0, 0.0), center + egui::vec2(7.0, 0.0)],
                stroke,
            );
            ui.painter().line_segment(
                [
                    center - egui::vec2(7.0, 0.0),
                    center + egui::vec2(-1.0, -6.0),
                ],
                stroke,
            );
            ui.painter().line_segment(
                [
                    center - egui::vec2(7.0, 0.0),
                    center + egui::vec2(-1.0, 6.0),
                ],
                stroke,
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, self.pending == 0, "Назад")
            });
            if response.on_hover_text("Назад").clicked() && self.pending == 0 {
                self.error = None;
                if self.stage == Stage::Setup {
                    self.intro = true;
                } else if self.stage == Stage::Phone {
                    self.submit(Command::CancelLogin);
                } else {
                    self.submit(Command::UsePhone);
                }
            }
        }
        if ui
            .put(
                egui::Rect::from_min_size(
                    header.right_top() - egui::vec2(128.0, 0.0),
                    egui::vec2(128.0, 56.0),
                ),
                egui::Button::new(RichText::new("НАСТРОЙКИ").color(ui.visuals().hyperlink_color))
                    .frame(false),
            )
            .clicked()
            && self.pending == 0
        {
            if self.stage != Stage::Setup {
                self.submit(Command::CancelLogin);
            }
            self.configure = true;
        }
        if ui
            .put(
                egui::Rect::from_min_size(
                    header.right_top() - egui::vec2(224.0, 0.0),
                    egui::vec2(96.0, 56.0),
                ),
                egui::Button::new(RichText::new("ПРОКСИ").color(ui.visuals().hyperlink_color))
                    .frame(false),
            )
            .clicked()
        {
            self.open_proxy_settings();
        }
        let top = ((height - 406.0) / 2.0).max(76.0);
        let width = WIDTH.min(ui.available_width());
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space((top - 68.0).max(8.0));
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_min_width(width);
                        if self.intro {
                            self.welcome(ui);
                        } else {
                            self.login_form(ui);
                        }
                    },
                );
            });
        });
        if self.configure {
            self.api_settings(ui.ctx());
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(80.0, 80.0), egui::Sense::hover());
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
            ui.add_space(32.0);
            if primary(ui, "Начать общение", self.pending == 0) {
                self.intro = false;
                self.focus_login = true;
            }
            self.login_status(ui);
        });
    }

    fn login_form(&mut self, ui: &mut egui::Ui) {
        let active = self.pending == 0;
        let top = ui.cursor().top();
        match self.stage {
            Stage::Setup | Stage::Phone => {
                ui.heading("Ваш номер телефона");
                at(ui, top + 34.0);
                ui.label(
                    RichText::new("Проверьте код страны и введите\nсвой номер телефона.")
                        .color(ui.visuals().weak_text_color()),
                );
                at(ui, top + 96.0);
                self.country_picker(ui, active);
                at(ui, top + 163.0);
                let mut enter = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 11.0;
                    if field(ui, &mut self.calling_code, "Код", 64.0, false, active).changed() {
                        self.country_iso =
                            crate::countries::for_code(&self.calling_code, &self.country_iso)
                                .map(|country| country.iso)
                                .unwrap_or("")
                                .into();
                    }
                    let response =
                        field(ui, &mut self.phone, "Номер телефона", 225.0, false, active);
                    if self.focus_login && active {
                        response.request_focus();
                        self.focus_login = false;
                    }
                    enter = response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter));
                });
                at(ui, top + 235.0);
                self.login_status(ui);
                at(ui, top + 266.0);
                if primary(ui, "Далее", active) || enter && active {
                    let phone = normalize_phone(&self.calling_code, &self.phone);
                    match validate_phone(&phone) {
                        Ok(()) => self.start_login(Command::Phone(Zeroizing::new(phone))),
                        Err(error) => self.error = Some(error.into()),
                    }
                }
                at(ui, top + 368.0);
                ui.vertical_centered(|ui| {
                    if ui
                        .add_enabled(active, egui::Link::new("Быстрый вход по QR-коду"))
                        .clicked()
                    {
                        self.start_login(Command::QrLogin);
                    }
                });
            }
            Stage::Code | Stage::Password => {
                let password = self.stage == Stage::Password;
                ui.heading(if password {
                    "Облачный пароль".to_owned()
                } else {
                    normalize_phone(&self.calling_code, &self.phone)
                });
                at(ui, top + 34.0);
                ui.label(
                    RichText::new(if password {
                        "Для вашего аккаунта включена\nдвухэтапная проверка."
                    } else {
                        "Введите код, полученный в Telegram\nили SMS."
                    })
                    .color(ui.visuals().weak_text_color()),
                );
                at(ui, top + 96.0);
                let response = if password {
                    field(ui, &mut self.password, "Пароль", WIDTH, true, active)
                } else {
                    field(ui, &mut self.code, "Код", WIDTH, false, active)
                };
                if self.focus_login && active {
                    response.request_focus();
                    self.focus_login = false;
                }
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                at(ui, top + 235.0);
                self.login_status(ui);
                at(ui, top + 266.0);
                let enabled = active
                    && if password {
                        !self.password.is_empty()
                    } else {
                        !self.code.trim().is_empty()
                    };
                if primary(ui, "Далее", enabled) || enter && enabled {
                    self.error = None;
                    let command = if password {
                        Command::Password(std::mem::replace(
                            &mut self.password,
                            Zeroizing::new(String::new()),
                        ))
                    } else {
                        Command::Code(std::mem::replace(
                            &mut self.code,
                            Zeroizing::new(String::new()),
                        ))
                    };
                    self.submit(command);
                }
            }
            Stage::Qr => self.qr_form(ui, top, active),
            Stage::Ready => {}
        }
    }

    fn country_picker(&mut self, ui: &mut egui::Ui, active: bool) {
        let countries = crate::countries::all();
        let selected = crate::countries::for_code(&self.calling_code, &self.country_iso);
        let name = selected
            .map(|country| country.name_ru)
            .unwrap_or("Код страны");
        ui.add_space(20.0);
        let response = ui
            .add_enabled_ui(active, |ui| {
                ui.scope(|ui| {
                    let widgets = &mut ui.style_mut().visuals.widgets;
                    for visuals in [
                        &mut widgets.inactive,
                        &mut widgets.hovered,
                        &mut widgets.active,
                    ] {
                        visuals.bg_fill = egui::Color32::TRANSPARENT;
                        visuals.weak_bg_fill = egui::Color32::TRANSPARENT;
                        visuals.bg_stroke = egui::Stroke::NONE;
                    }
                    ui.spacing_mut().button_padding = egui::vec2(3.0, 8.0);
                    egui::ComboBox::from_id_salt("country")
                        .width(WIDTH)
                        .height(280.0)
                        .selected_text(RichText::new(name).size(16.0))
                        .show_ui(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.country_search)
                                    .hint_text("Поиск страны или кода")
                                    .desired_width(WIDTH),
                            );
                            let query = self.country_search.to_lowercase();
                            for country in countries.iter().filter(|country| {
                                query.is_empty()
                                    || country.name.to_lowercase().contains(&query)
                                    || country.name_ru.to_lowercase().contains(&query)
                                    || country.iso.to_lowercase() == query
                                    || country.code.contains(query.trim_start_matches('+'))
                            }) {
                                if ui
                                    .selectable_label(
                                        country.iso == self.country_iso,
                                        format!("{}  +{}", country.name_ru, country.code),
                                    )
                                    .clicked()
                                {
                                    self.country_iso = country.iso.into();
                                    self.calling_code = format!("+{}", country.code);
                                    self.country_search.clear();
                                }
                            }
                        })
                        .response
                })
                .inner
            })
            .inner;
        let color = ui.visuals().widgets.noninteractive.bg_stroke.color;
        ui.painter().line_segment(
            [response.rect.left_bottom(), response.rect.right_bottom()],
            egui::Stroke::new(1.0, color),
        );
    }

    fn qr_form(&mut self, ui: &mut egui::Ui, top: f32, active: bool) {
        ui.vertical_centered(|ui| {
            if let Some(code) = &self.qr {
                if !code.expired() {
                    code.show(ui);
                } else if primary(ui, "Обновить QR-код", active) {
                    self.submit(Command::QrLogin);
                }
            } else if active && self.error.is_some() {
                if primary(ui, "Повторить запрос QR-кода", true) {
                    self.error = None;
                    self.submit(Command::QrLogin);
                }
            } else {
                ui.spinner();
            }
        });
        at(ui, top + 196.0);
        ui.heading(RichText::new("Вход в Telegram по QR-коду").size(20.0));
        at(ui, top + 232.0);
        ui.label("1. Откройте Telegram на телефоне.");
        ui.label("2. Настройки → Устройства →\n    Подключить устройство.");
        ui.label("3. Отсканируйте этот QR-код.");
        self.login_status(ui);
        at(ui, top + 360.0);
        ui.vertical_centered(|ui| {
            if ui
                .add_enabled(active, egui::Link::new("Вход по номеру телефона"))
                .clicked()
            {
                self.submit(Command::UsePhone);
            }
        });
    }

    fn login_status(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if self.pending > 0 {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Подключение…");
            });
        }
    }

    pub(super) fn start_login(&mut self, command: Command) {
        self.error = None;
        if self.stage == Stage::Setup {
            match Credentials::parse(&self.api_id, &self.api_hash) {
                Ok(credentials) => {
                    if self.submit(Command::Connect(credentials)) {
                        self.login_after_connect = Some(command);
                    }
                    return;
                }
                Err(_) => {
                    self.configure = true;
                    return;
                }
            }
        }
        self.submit(command);
    }
}

fn at(ui: &mut egui::Ui, y: f32) {
    ui.add_space((y - ui.cursor().top()).max(0.0));
}

fn field(
    ui: &mut egui::Ui,
    value: &mut String,
    label: &str,
    width: f32,
    password: bool,
    enabled: bool,
) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 61.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let label = ui.label(
                RichText::new(label)
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
            let response = ui
                .add_enabled(
                    enabled,
                    egui::TextEdit::singleline(value)
                        .password(password)
                        .font(egui::FontId::proportional(16.0))
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::symmetric(3, 8))
                        .desired_width(width - 6.0),
                )
                .labelled_by(label.id);
            let color = if response.has_focus() {
                ui.visuals().hyperlink_color
            } else {
                ui.visuals().widgets.noninteractive.bg_stroke.color
            };
            ui.painter().line_segment(
                [response.rect.left_bottom(), response.rect.right_bottom()],
                egui::Stroke::new(if response.has_focus() { 2.0 } else { 1.0 }, color),
            );
            response
        },
    )
    .inner
}

fn normalize_phone(code: &str, number: &str) -> String {
    let number: String = number
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !matches!(c, '(' | ')' | '-'))
        .collect();
    if number.starts_with('+') {
        number
    } else {
        format!("{}{number}", code.trim())
    }
}

fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.add_enabled(
            enabled,
            egui::Button::new(RichText::new(text).color(egui::Color32::WHITE).font(
                egui::FontId::new(13.0, egui::FontFamily::Name("semibold".into())),
            ))
            .fill(theme::ACCENT)
            .corner_radius(6)
            .min_size(egui::vec2(ui.available_width(), 42.0)),
        )
        .clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_phone_number_overrides_country_without_dropping_validation() {
        assert_eq!(normalize_phone("+7", "999 123-45-67"), "+79991234567");
        assert_eq!(normalize_phone("+7", "+1 (202) 555-0123"), "+12025550123");
        assert!(validate_phone(&normalize_phone("+7", "abcd")).is_err());
    }
}
