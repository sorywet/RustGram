// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl RustGram {
    pub(super) fn dialogs(&mut self, ui: &mut egui::Ui) {
        ui.heading("Диалоги");
        ui.label("Личные чаты и группы из первых 100 диалогов");
        ui.label("Каналы пока недоступны");
        if ui
            .add_enabled(self.pending == 0, egui::Button::new("Обновить"))
            .clicked()
        {
            self.error = None;
            self.dirty = true;
            self.read = None;
        }
        let mut selected = None;
        egui::ScrollArea::vertical().id_salt("dialogs").show_rows(
            ui,
            44.0,
            self.dialogs.len(),
            |ui, range| {
                for index in range {
                    let dialog = &self.dialogs[index];
                    let active = self.selected.is_some_and(|peer| peer.id == dialog.peer.id);
                    let response = ui.add_enabled(
                        self.pending == 0,
                        egui::Button::new(&dialog.title)
                            .selected(active)
                            .truncate()
                            .min_size(egui::vec2(ui.available_width(), 44.0)),
                    );
                    if response.on_hover_text(&dialog.title).clicked() {
                        selected = Some(dialog.peer);
                    }
                }
            },
        );
        if let Some(peer) = selected {
            self.selected = Some(peer);
            self.messages.clear();
            self.read = None;
            self.last_typing = None;
            self.error = None;
            self.older_available = true;
            self.submit(Command::History { peer, before: None });
        }
        if self.dialogs.is_empty() && self.pending == 0 {
            ui.label("Доступных диалогов нет. Попробуйте обновить список.");
        }
    }

    fn composer(&mut self, ui: &mut egui::Ui, peer: PeerRef) {
        let mut send = false;
        let mut typing = false;
        ui.add_enabled_ui(self.pending == 0, |ui| {
            let draft = self.drafts.entry(peer.id).or_default();
            let response = ui.add(
                egui::TextEdit::multiline(draft)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .hint_text("Сообщение"),
            );
            typing = response.changed() && !draft.is_empty();
            let shortcut = response.has_focus()
                && ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                send = ui
                    .add_enabled(
                        validate_message(draft).is_ok(),
                        egui::Button::new("Отправить"),
                    )
                    .clicked()
                    || shortcut;
                ui.label("Ctrl/Cmd + Enter");
            });
        });
        if send {
            let text = self.drafts.get(&peer.id).cloned().unwrap_or_default();
            match validate_message(&text) {
                Ok(()) => {
                    self.error = None;
                    self.submit(Command::Send { peer, text });
                }
                Err(error) => self.error = Some(error.into()),
            }
        } else if typing
            && self
                .last_typing
                .is_none_or(|instant| instant.elapsed() >= Duration::from_secs(5))
            && self.submit(Command::Typing(peer))
        {
            self.last_typing = Some(Instant::now());
        }
    }

    pub(super) fn conversation(&mut self, ui: &mut egui::Ui) {
        let Some(peer) = self.selected else {
            ui.centered_and_justified(|ui| {
                ui.label("Выберите диалог");
            });
            return;
        };
        let title = self
            .dialogs
            .iter()
            .find(|dialog| dialog.peer.id == peer.id)
            .map(|dialog| dialog.title.as_str())
            .unwrap_or("Диалог");
        egui::Panel::top("conversation_title").show(ui, |ui| {
            ui.heading(title);
        });
        egui::Panel::bottom("composer").show(ui, |ui| self.composer(ui, peer));
        let mut read = None;
        egui::ScrollArea::vertical()
            .id_salt(("messages", peer.id))
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if self.older_available
                    && self.messages.len() < 300
                    && !self.messages.is_empty()
                    && ui
                        .add_enabled(
                            self.pending == 0,
                            egui::Button::new("Загрузить предыдущие сообщения"),
                        )
                        .clicked()
                {
                    self.submit(Command::History {
                        peer,
                        before: self.messages.first().map(|message| message.id),
                    });
                }
                for message in &self.messages {
                    ui.separator();
                    let sender = if message.outgoing {
                        "Вы"
                    } else {
                        &message.sender
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(sender).strong());
                        ui.weak(&message.date);
                    });
                    let response = ui.add(egui::Label::new(&message.text).wrap().selectable(true));
                    if ui.is_rect_visible(response.rect) {
                        read = Some(message.id);
                    }
                }
                if self.messages.is_empty() && self.pending == 0 {
                    ui.label("Сообщений нет");
                }
            });
        let newest = self.messages.last().map(|message| message.id);
        if let Some(max_id) = read
            && self.pending == 0
            && read == newest
            && ui.ctx().input(|input| input.focused)
            && self.read != read.map(|id| (peer.id, id))
            && self.submit(Command::Read { peer, max_id })
        {
            self.read = Some((peer.id, max_id));
        }
    }
}
