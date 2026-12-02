// SPDX-License-Identifier: GPL-3.0-only
use super::*;

impl RustGram {
    pub(super) fn dialogs(&mut self, ui: &mut egui::Ui) {
        ui.heading("Диалоги");
        let focus_search =
            ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K));
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.dialog_search)
                .hint_text("Поиск по чатам")
                .desired_width(f32::INFINITY),
        );
        if focus_search {
            response.request_focus();
        }
        let enter = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if response.changed() {
            self.global_results = None;
            self.global_search = false;
        }
        let query = self.dialog_search.trim().to_owned();
        if ui
            .add_enabled(
                self.pending == 0 && !query.is_empty() && query.len() <= 1024,
                egui::Button::new("Искать сообщения везде"),
            )
            .clicked()
            || enter && self.pending == 0 && !query.is_empty() && query.len() <= 1024
        {
            self.global_search = true;
            self.global_results = None;
            self.error = None;
            self.submit(Command::GlobalSearch { query });
        }
        if self.global_search {
            if ui.button("Назад к чатам").clicked() {
                self.global_search = false;
                self.global_results = None;
            } else {
                self.global_search_view(ui);
                return;
            }
        }
        if ui
            .add_enabled(self.pending == 0, egui::Button::new("Обновить"))
            .clicked()
        {
            self.error = None;
            self.dirty = true;
            self.read = None;
        }
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.archive_view && self.folder_id.is_none(), "Все чаты")
                .clicked()
            {
                self.archive_view = false;
                self.folder_id = None;
            }
            if ui.selectable_label(self.archive_view, "Архив").clicked() {
                self.archive_view = true;
                self.folder_id = None;
            }
        });
        if !self.folders.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for folder in &self.folders {
                    if ui
                        .selectable_label(self.folder_id == Some(folder.id), &folder.title)
                        .clicked()
                    {
                        self.folder_id = Some(folder.id);
                        self.archive_view = false;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.pending == 0, egui::Button::new("+ Папка"))
                .clicked()
                && let Some(id) =
                    (2..=1000).find(|id| !self.folders.iter().any(|folder| folder.id == *id))
            {
                self.folder_editor = Some(FolderEditor {
                    edit: FolderEdit {
                        id,
                        expected: None,
                        title: String::new(),
                        rules: FolderRules::default(),
                        included: Vec::new(),
                    },
                    query: String::new(),
                });
            }
            if let Some(folder) = self
                .folder_id
                .and_then(|id| self.folders.iter().find(|folder| folder.id == id))
                && let Some(rules) = folder.rules
                && ui
                    .add_enabled(self.pending == 0, egui::Button::new("Изменить папку"))
                    .clicked()
            {
                self.folder_editor = Some(FolderEditor {
                    edit: FolderEdit {
                        id: folder.id,
                        expected: Some((folder.title.clone(), rules)),
                        title: folder.title.clone(),
                        rules,
                        included: Vec::new(),
                    },
                    query: String::new(),
                });
            }
        });
        let query = self.dialog_search.trim().to_lowercase();
        let folder = self
            .folder_id
            .and_then(|id| self.folders.iter().find(|folder| folder.id == id));
        let mut visible: Vec<_> = self
            .dialogs
            .iter()
            .filter(|dialog| {
                let in_view = if let Some(folder) = folder {
                    folder.members.contains(&dialog.peer.id)
                } else {
                    dialog.archived == self.archive_view
                };
                in_view && dialog.title.to_lowercase().contains(query.as_str())
            })
            .collect();
        if let Some(folder) = folder {
            visible
                .sort_by_key(|dialog| folder.members.iter().position(|id| *id == dialog.peer.id));
        }
        if let Some(target) = &self.pending_chat {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    self.dialogs
                        .iter()
                        .find(|dialog| dialog.peer.id == target.peer.id)
                        .map_or("Загрузка истории…", |dialog| {
                            dialog.title.as_str()
                        }),
                );
            });
        }
        let mut selected = None;
        let mut manage = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("dialogs").show_rows(
            ui,
            62.0,
            visible.len(),
            |ui, range| {
                for index in range {
                    let dialog = visible[index];
                    let active = self.selected.is_some_and(|peer| peer.id == dialog.peer.id);
                    let draft = self
                        .drafts
                        .get(&dialog.peer.id)
                        .map(String::as_str)
                        .filter(|text| !text.trim().is_empty());
                    let response = ui
                        .add_enabled_ui(self.pending == 0, |ui| {
                            dialog_row(ui, dialog, active, draft)
                        })
                        .inner;
                    response.context_menu(|ui| {
                        if self.pending == 0 {
                            manage = dialog_menu(ui, dialog)
                                .map(|action| (dialog.peer, action))
                                .or(manage);
                        }
                    });
                    if response.on_hover_text(&dialog.title).clicked() {
                        selected = Some(dialog.peer);
                    }
                }
            },
        );
        let empty = visible.is_empty();
        if let Some((peer, action)) = manage {
            self.error = None;
            self.submit(Command::ManageDialog { peer, action });
        }
        if ui
            .add_enabled(self.pending == 0, egui::Button::new("Загрузить ещё чаты"))
            .clicked()
        {
            self.error = None;
            self.submit(Command::MoreDialogs);
        }
        if empty && !query.is_empty() {
            ui.label("Среди загруженных чатов ничего не найдено");
        }
        if let Some(peer) = selected
            && self.selected.is_none_or(|current| current.id != peer.id)
        {
            self.request_chat(peer, None);
        }
        if !self.dialogs_loaded {
            if self.pending > 0 {
                ui.spinner();
                ui.label("Загрузка чатов…");
            } else {
                ui.label("Список чатов не обновлён. Нажмите «Обновить».");
            }
        } else if self.dialogs.is_empty() && query.is_empty() && self.pending == 0 {
            ui.label("Доступных диалогов нет. Попробуйте обновить список.");
        }
    }

    pub(super) fn folder_window(&mut self, context: &egui::Context) {
        let Some(mut editor) = self.folder_editor.take() else {
            return;
        };
        let creating = editor.edit.expected.is_none();
        let mut open = true;
        let mut save = false;
        egui::Window::new(if creating {
            "Создать папку"
        } else {
            "Изменить папку"
        })
        .open(&mut open)
        .collapsible(false)
        .default_width(360.0)
        .show(context, |ui| {
            ui.add_enabled_ui(self.pending == 0, |ui| {
                let label = ui.label("Название");
                ui.text_edit_singleline(&mut editor.edit.title)
                    .labelled_by(label.id);
                ui.separator();
                ui.strong("Включённые категории");
                let rules = &mut editor.edit.rules;
                ui.checkbox(&mut rules.contacts, "Контакты");
                ui.checkbox(&mut rules.non_contacts, "Не контакты");
                ui.checkbox(&mut rules.groups, "Группы");
                ui.checkbox(&mut rules.broadcasts, "Каналы");
                ui.checkbox(&mut rules.bots, "Боты");
                ui.strong("Исключить");
                ui.checkbox(&mut rules.exclude_muted, "Без звука");
                ui.checkbox(&mut rules.exclude_read, "Прочитанные");
                ui.checkbox(&mut rules.exclude_archived, "Архивные");
                if creating {
                    ui.strong("Отдельные чаты");
                    ui.add(egui::TextEdit::singleline(&mut editor.query).hint_text("Найти чат"));
                    let query = editor.query.trim().to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(190.0)
                        .show(ui, |ui| {
                            for dialog in &self.dialogs {
                                if !dialog.title.to_lowercase().contains(query.as_str()) {
                                    continue;
                                }
                                let mut included = editor
                                    .edit
                                    .included
                                    .iter()
                                    .any(|peer| peer.id == dialog.peer.id);
                                if ui.checkbox(&mut included, &dialog.title).changed() {
                                    if included && editor.edit.included.len() < 100 {
                                        editor.edit.included.push(dialog.peer);
                                    } else if !included {
                                        editor
                                            .edit
                                            .included
                                            .retain(|peer| peer.id != dialog.peer.id);
                                    }
                                }
                            }
                        });
                    ui.label(format!("Выбрано: {} из 100", editor.edit.included.len()));
                } else {
                    ui.weak("Существующие явные списки чатов и закрепления сохраняются.");
                }
                let valid = validate_folder_title(editor.edit.title.trim()).is_ok()
                    && (!creating || rules.has_categories() || !editor.edit.included.is_empty());
                save = ui
                    .add_enabled(valid, egui::Button::new("Сохранить"))
                    .clicked();
            });
        });
        if save {
            editor.edit.title = editor.edit.title.trim().to_owned();
            self.error = None;
            self.submit(Command::SaveFolder(editor.edit.clone()));
        }
        if open || self.pending != 0 {
            self.folder_editor = Some(editor);
        }
    }

    fn composer(&mut self, ui: &mut egui::Ui, peer: PeerRef) {
        let mut send = false;
        let mut typing = false;
        let mut cancel = false;
        let editing = self.edits.contains_key(&peer.id);
        let reply = self.reply_targets.get(&peer.id).copied();
        let mut remove_attachment = false;
        ui.add_enabled_ui(self.pending == 0, |ui| {
            if !editing {
                if let Some(attachment) = self.attachments.get_mut(&peer.id) {
                    ui.horizontal(|ui| {
                        remove_attachment = ui.button("×").clicked();
                        ui.label("Путь к файлу");
                        ui.add(
                            egui::TextEdit::singleline(&mut attachment.path)
                                .desired_width((ui.available_width() - 12.0).max(64.0)),
                        );
                    });
                    ui.checkbox(&mut attachment.photo, "Отправить как фото");
                } else if ui.button("Прикрепить файл").clicked() {
                    self.attachments.insert(peer.id, AttachmentDraft::default());
                }
            }
            if editing || reply.is_some() {
                ui.horizontal(|ui| {
                    cancel = ui.button("×").on_hover_text("Отменить").clicked();
                    if editing {
                        ui.label(RichText::new("Редактирование сообщения").strong());
                    } else if let Some(id) = reply {
                        let preview = self
                            .messages
                            .iter()
                            .find(|message| message.id == id)
                            .map(|message| message.text.as_str());
                        ui.add(
                            egui::Label::new(preview.unwrap_or("Ответ на сообщение")).truncate(),
                        );
                    }
                });
            }
            let attachment = self.attachments.get(&peer.id).filter(|_| !editing);
            let draft = if let Some(edit) = self.edits.get_mut(&peer.id) {
                &mut edit.text
            } else {
                self.drafts.entry(peer.id).or_default()
            };
            let response = ui.add(
                egui::TextEdit::multiline(draft)
                    .id_salt(("composer", peer.id))
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        egui::Key::Enter,
                    ))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Сообщение"),
            );
            if self.focus_composer && self.pending == 0 {
                response.request_focus();
                self.focus_composer = false;
            }
            typing = !editing && response.changed() && !draft.is_empty();
            let shortcut = self.pending == 0
                && response.has_focus()
                && ui.input(|input| {
                    input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key {
                                key: egui::Key::Enter,
                                pressed: true,
                                repeat: false,
                                modifiers,
                                ..
                            } if !modifiers.shift && !modifiers.alt
                        )
                    })
                });
            ui.horizontal(|ui| {
                let label = if editing {
                    "Сохранить"
                } else {
                    "Отправить"
                };
                let valid = self.history_verified
                    && if let Some(attachment) = attachment {
                        !attachment.path.trim().is_empty() && validate_caption(draft).is_ok()
                    } else {
                        validate_message(draft).is_ok()
                    };
                send =
                    ui.add_enabled(valid, egui::Button::new(label)).clicked() || shortcut && valid;
                ui.label("Enter · Shift+Enter — новая строка");
            });
        });
        if remove_attachment {
            self.attachments.remove(&peer.id);
        } else if cancel {
            if editing {
                self.edits.remove(&peer.id);
            } else {
                self.reply_targets.remove(&peer.id);
            }
        } else if send {
            let mut upload_cancel = None;
            let command = if let Some(edit) = self.edits.get(&peer.id) {
                Command::Edit {
                    peer,
                    id: edit.id,
                    original: edit.original.clone(),
                    text: edit.text.clone(),
                }
            } else if let Some(attachment) = self.attachments.get(&peer.id) {
                let (cancel, receiver) = tokio::sync::oneshot::channel();
                upload_cancel = Some(cancel);
                Command::SendFile {
                    peer,
                    path: attachment.path.trim().into(),
                    caption: self.drafts.get(&peer.id).cloned().unwrap_or_default(),
                    photo: attachment.photo,
                    reply_to: reply,
                    cancel: receiver,
                }
            } else {
                Command::Send {
                    peer,
                    text: self.drafts.get(&peer.id).cloned().unwrap_or_default(),
                    reply_to: reply,
                }
            };
            let valid = match &command {
                Command::Edit { text, .. } | Command::Send { text, .. } => validate_message(text),
                Command::SendFile { caption, .. } => validate_caption(caption),
                _ => unreachable!(),
            };
            match valid {
                Ok(()) => {
                    self.error = None;
                    if self.submit(command) && upload_cancel.is_some() {
                        self.transfer_cancel = upload_cancel;
                    }
                }
                Err(error) => self.error = Some(error.into()),
            }
        } else if typing
            && self.history_verified
            && self
                .last_typing
                .is_none_or(|instant| instant.elapsed() >= Duration::from_secs(5))
            && self.submit(Command::Typing(peer))
        {
            self.last_typing = Some(Instant::now());
        }
    }

    fn confirm_delete(&mut self, ui: &mut egui::Ui, peer: PeerRef) {
        let Some((target, id)) = self.delete_confirmation else {
            return;
        };
        if target != peer.id {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Удалить сообщение у всех участников?");
            if ui.button("Отмена").clicked() {
                self.delete_confirmation = None;
            }
            if ui
                .add_enabled(self.pending == 0, egui::Button::new("Удалить у всех"))
                .clicked()
            {
                self.error = None;
                if self.submit(Command::Delete { peer, id }) {
                    self.delete_confirmation = None;
                }
            }
        });
    }

    pub(super) fn forward_window(&mut self, context: &egui::Context) {
        let Some(mut draft) = self.forward_draft.take() else {
            return;
        };
        let mut open = true;
        let mut send = false;
        egui::Window::new("Переслать сообщения")
            .open(&mut open)
            .collapsible(false)
            .default_width(340.0)
            .show(context, |ui| {
                ui.add_enabled_ui(self.pending == 0, |ui| {
                    ui.label(format!("Сообщений: {}", draft.ids.len()));
                    ui.add(egui::TextEdit::singleline(&mut draft.query).hint_text("Поиск чата"));
                    let query = draft.query.trim().to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            for dialog in &self.dialogs {
                                if !dialog.can_write
                                    || !dialog.title.to_lowercase().contains(query.as_str())
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(
                                        draft.destination.is_some_and(|destination| {
                                            destination.id == dialog.peer.id
                                        }),
                                        &dialog.title,
                                    )
                                    .clicked()
                                {
                                    draft.destination = Some(dialog.peer);
                                }
                            }
                        });
                    if let Some(destination) = draft.destination
                        && let Some(dialog) = self
                            .dialogs
                            .iter()
                            .find(|dialog| dialog.peer.id == destination.id && dialog.can_write)
                    {
                        ui.label(format!("Получатель: {}", dialog.title));
                        send = ui.button("Переслать").clicked();
                    }
                });
            });
        if send && let Some(destination) = draft.destination {
            self.error = None;
            self.submit(Command::Forward {
                peer: draft.source,
                ids: draft.ids.clone(),
                destination,
            });
        }
        if open || self.pending != 0 {
            self.forward_draft = Some(draft);
        }
    }

    fn global_search_view(&mut self, ui: &mut egui::Ui) {
        let Some((_, hits)) = &self.global_results else {
            if self.pending > 0 {
                ui.spinner();
                ui.label("Поиск сообщений…");
            } else {
                ui.label("Повторите поиск сообщений во всех чатах.");
            }
            return;
        };
        ui.label(format!("Результаты: {} (до {PAGE_SIZE})", hits.len()));
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("global_messages")
            .show(ui, |ui| {
                for hit in hits {
                    let preview: String = hit.message.text.chars().take(140).collect();
                    if ui
                        .add_enabled(
                            self.pending == 0,
                            egui::Button::new(format!("{}\n{preview}", hit.title)).wrap(),
                        )
                        .clicked()
                    {
                        selected =
                            Some((hit.peer, hit.title.clone(), hit.message.id, hit.can_write));
                    }
                }
            });
        if let Some((peer, title, id, writable)) = selected {
            self.request_chat(peer, Some((title, writable, id)));
        }
    }

    fn search_view(&mut self, ui: &mut egui::Ui, peer: PeerRef) {
        let Some((_, messages)) = &self.search_results else {
            if self.pending > 0 {
                ui.spinner();
                ui.label("Поиск сообщений…");
            } else {
                ui.label("Введите запрос или повторите поиск после обновления чата.");
            }
            return;
        };
        ui.label(format!("Найдено: {} (до {PAGE_SIZE})", messages.len()));
        let mut target = None;
        egui::ScrollArea::vertical()
            .id_salt("message_search_results")
            .show(ui, |ui| {
                for message in messages {
                    let _ = message_bubble(ui, message, false, None, None, false);
                    if ui
                        .add_enabled(self.pending == 0, egui::Button::new("Перейти к сообщению"))
                        .clicked()
                    {
                        target = Some(message.id);
                    }
                }
            });
        if let Some(id) = target {
            self.error = None;
            self.submit(Command::Navigate {
                peer,
                direction: HistoryDirection::Around(id),
            });
        }
    }

    fn browse_view(&mut self, ui: &mut egui::Ui, peer: PeerRef) {
        let Some(browse) = &self.browse else {
            return;
        };
        let kind = browse.kind;
        let mut requested = None;
        let mut jump = None;
        ui.horizontal(|ui| {
            ui.strong(kind.label());
            if ui.button("К истории").clicked() {
                requested = Some(None);
            }
        });
        if !browse.loaded {
            if ui
                .add_enabled(self.pending == 0, egui::Button::new("Загрузить"))
                .clicked()
            {
                requested = Some(Some(None));
            }
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("browse", peer.id, kind.label()))
                .show(ui, |ui| {
                    for message in &browse.messages {
                        let _ = message_bubble(
                            ui,
                            message,
                            false,
                            self.previews.get(&(peer.id, message.id)),
                            None,
                            false,
                        );
                        if ui
                            .add_enabled(
                                self.pending == 0,
                                egui::Button::new("Перейти к сообщению"),
                            )
                            .clicked()
                        {
                            jump = Some(message.id);
                        }
                    }
                    if browse.messages.is_empty() {
                        ui.label("Нет сообщений этой категории");
                    }
                    if browse.more
                        && let Some(last) = browse.messages.last()
                        && ui
                            .add_enabled(self.pending == 0, egui::Button::new("Загрузить ещё"))
                            .clicked()
                    {
                        requested = Some(Some(Some(last.id)));
                    }
                });
        }
        if let Some(id) = jump {
            self.error = None;
            self.submit(Command::Navigate {
                peer,
                direction: HistoryDirection::Around(id),
            });
        } else if let Some(requested) = requested {
            if let Some(before) = requested {
                self.error = None;
                self.submit(Command::Browse { peer, kind, before });
            } else {
                self.browse = None;
            }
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
            .or(self.external_title.as_deref())
            .unwrap_or("Диалог");
        let title = title.to_owned();
        egui::Panel::top("conversation_title").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(title);
                if ui
                    .add_enabled(
                        self.pending == 0 && self.history_verified,
                        egui::Button::new(if self.selecting {
                            "Снять выделение"
                        } else {
                            "Выбрать"
                        }),
                    )
                    .clicked()
                {
                    if self.selecting {
                        self.clear_selection();
                    } else {
                        self.selecting = true;
                    }
                }
                ui.menu_button("Медиа и закрепления", |ui| {
                    for kind in BrowseKind::ALL {
                        if ui
                            .add_enabled(self.pending == 0, egui::Button::new(kind.label()))
                            .clicked()
                        {
                            self.error = None;
                            self.message_search = None;
                            self.search_results = None;
                            self.browse = Some(BrowseState {
                                peer: peer.id,
                                kind,
                                messages: Vec::new(),
                                loaded: false,
                                more: false,
                            });
                            self.submit(Command::Browse {
                                peer,
                                kind,
                                before: None,
                            });
                            ui.close();
                        }
                    }
                });
                if ui.button("Поиск").clicked() {
                    self.browse = None;
                    if self.message_search.is_some() {
                        self.message_search = None;
                        self.search_results = None;
                    } else {
                        self.message_search = Some(String::new());
                    }
                }
            });
            let mut requested = None;
            if let Some(query) = &mut self.message_search {
                ui.horizontal(|ui| {
                    let response = ui.add(
                        egui::TextEdit::singleline(query)
                            .hint_text("Поиск сообщений в чате")
                            .desired_width((ui.available_width() - 92.0).max(64.0)),
                    );
                    if response.changed() {
                        self.search_results = None;
                    }
                    let ready =
                        self.pending == 0 && !query.trim().is_empty() && query.trim().len() <= 1024;
                    if ui.add_enabled(ready, egui::Button::new("Найти")).clicked()
                        || ready
                            && response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        requested = Some(query.trim().to_owned());
                    }
                });
            }
            if let Some(query) = requested {
                self.search_results = None;
                self.error = None;
                self.submit(Command::Search { peer, query });
            }
        });
        if self
            .browse
            .as_ref()
            .is_some_and(|browse| browse.peer == peer.id)
        {
            self.browse_view(ui, peer);
            return;
        }
        if self.message_search.is_some() {
            self.search_view(ui, peer);
            return;
        }
        if self.selecting {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Выбрано: {} / {MAX_SELECTION}",
                    self.selected_messages.len()
                ));
                if ui
                    .add_enabled(
                        self.pending == 0
                            && self.history_verified
                            && !self.selected_messages.is_empty(),
                        egui::Button::new("Переслать выбранные"),
                    )
                    .clicked()
                {
                    self.forward_draft = Some(ForwardDraft {
                        source: peer,
                        ids: self.selected_messages.iter().copied().collect(),
                        query: String::new(),
                        destination: None,
                    });
                }
                if ui.button("Отмена").clicked() {
                    self.clear_selection();
                }
            });
        }
        let writable = self
            .dialogs
            .iter()
            .find(|dialog| dialog.peer.id == peer.id)
            .map_or(self.external_writable, |dialog| dialog.can_write);
        egui::Panel::bottom("composer").show(ui, |ui| {
            self.confirm_delete(ui, peer);
            if writable {
                self.composer(ui, peer);
            } else {
                ui.label("Чат доступен для чтения");
            }
        });
        if !self.history_verified {
            ui.horizontal_wrapped(|ui| {
                if self.pending > 0 {
                    ui.spinner();
                    ui.label("Обновление истории…");
                } else {
                    ui.label("История не обновлена.");
                    if ui.button("Загрузить последние сообщения").clicked()
                    {
                        self.error = None;
                        self.submit(Command::History { peer, before: None });
                    }
                }
            });
        }
        if self.history_verified
            && self.historical
            && ui
                .add_enabled(
                    self.pending == 0,
                    egui::Button::new("К последним сообщениям"),
                )
                .clicked()
        {
            self.error = None;
            self.submit(Command::History { peer, before: None });
        }
        let mut read = None;
        let mut action = None;
        let mut scrolled = false;
        let unread_after = self
            .dialogs
            .iter()
            .find(|dialog| dialog.peer.id == peer.id && dialog.unread > 0)
            .map(|dialog| dialog.read_inbox_max_id);
        let mut unread_shown = false;
        let background = if ui.visuals().dark_mode {
            egui::Color32::from_rgb(14, 22, 33)
        } else {
            egui::Color32::from_rgb(218, 228, 213)
        };
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0.0, background);
        egui::ScrollArea::vertical()
            .id_salt(("messages", peer.id))
            .stick_to_bottom(!self.historical && self.scroll_target.is_none())
            .show(ui, |ui| {
                if self.history_verified
                    && self.older_available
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
                ui.spacing_mut().item_spacing.y = 4.0;
                let mut day = None;
                for message in &self.messages {
                    let date = message.date.get(..10).filter(|date| {
                        date.as_bytes().get(4) == Some(&b'-')
                            && date.as_bytes().get(7) == Some(&b'-')
                    });
                    if date != day {
                        day = date;
                        if let Some(date) = date {
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(date).small().strong());
                            });
                        }
                    }
                    if !unread_shown
                        && !message.outgoing
                        && unread_after.is_some_and(|id| message.id > id)
                    {
                        ui.horizontal_centered(|ui| {
                            ui.separator();
                            ui.label(RichText::new("Непрочитанные сообщения").color(theme::ACCENT));
                            ui.separator();
                        });
                        unread_shown = true;
                    }
                    if self.selecting && message.can_forward {
                        let mut checked = self.selected_messages.contains(&message.id);
                        if ui
                            .add_enabled(
                                self.pending == 0
                                    && self.history_verified
                                    && (checked || self.selected_messages.len() < MAX_SELECTION),
                                egui::Checkbox::new(&mut checked, "Выбрать сообщение"),
                            )
                            .changed()
                        {
                            if checked {
                                self.selected_messages.insert(message.id);
                            } else {
                                self.selected_messages.remove(&message.id);
                            }
                        }
                    }
                    let quote = message
                        .reply_to
                        .and_then(|id| self.messages.iter().find(|candidate| candidate.id == id))
                        .map(|candidate| candidate.text.as_str());
                    let rendered = ui.scope(|ui| {
                        message_bubble(
                            ui,
                            message,
                            self.pending == 0
                                && self.history_verified
                                && !self.selecting
                                && !self.edits.contains_key(&peer.id),
                            self.previews.get(&(peer.id, message.id)),
                            quote,
                            true,
                        )
                    });
                    if self.scroll_target == Some(message.id) {
                        ui.scroll_to_rect(rendered.response.rect, Some(egui::Align::Center));
                        scrolled = true;
                    }
                    let (visible, choice) = rendered.inner;
                    if visible {
                        read = Some(message.id);
                    }
                    if let Some(choice) = choice {
                        action = Some((message.id, choice));
                    }
                }
                if self.history_verified
                    && self.newer_available
                    && let Some(last) = self.messages.last()
                    && ui
                        .add_enabled(self.pending == 0, egui::Button::new("Загрузить следующие"))
                        .clicked()
                {
                    self.submit(Command::Navigate {
                        peer,
                        direction: HistoryDirection::Newer(last.id),
                    });
                }
                if self.messages.is_empty() && self.history_verified && self.pending == 0 {
                    ui.label("Сообщений нет");
                }
            });
        if scrolled {
            self.scroll_target = None;
        }
        if let Some((id, choice)) = action
            && let Some(message) = self.messages.iter().find(|message| message.id == id)
        {
            match choice {
                MessageAction::Reply => {
                    self.reply_targets.insert(peer.id, id);
                    self.focus_composer = true;
                }
                MessageAction::Jump(target) => {
                    if self.messages.iter().any(|message| message.id == target) {
                        self.scroll_target = Some(target);
                    } else {
                        self.error = None;
                        self.submit(Command::Navigate {
                            peer,
                            direction: HistoryDirection::Around(target),
                        });
                    }
                }
                MessageAction::Edit => {
                    self.edits.entry(peer.id).or_insert_with(|| EditDraft {
                        id,
                        original: message.text.clone(),
                        text: message.text.clone(),
                    });
                    self.focus_composer = true;
                }
                MessageAction::Delete => {
                    self.delete_confirmation = Some((peer.id, id));
                }
                MessageAction::Select => {
                    self.selecting = true;
                    if self.selected_messages.len() < MAX_SELECTION {
                        self.selected_messages.insert(id);
                    }
                }
                MessageAction::Forward => {
                    self.forward_draft = Some(ForwardDraft {
                        source: peer,
                        ids: vec![id],
                        query: String::new(),
                        destination: None,
                    });
                }
                MessageAction::React(emoji) => {
                    self.error = None;
                    self.submit(Command::React { peer, id, emoji });
                }
                MessageAction::Pin(pinned) => {
                    self.error = None;
                    self.submit(Command::PinMessage { peer, id, pinned });
                }
                MessageAction::Preview => {
                    self.error = None;
                    let (cancel, receiver) = tokio::sync::oneshot::channel();
                    if self.submit(Command::PreviewPhoto {
                        peer,
                        id,
                        cancel: receiver,
                    }) {
                        self.transfer_cancel = Some(cancel);
                    }
                }
                MessageAction::Download => {
                    self.error = None;
                    self.notice = None;
                    let (cancel, receiver) = tokio::sync::oneshot::channel();
                    if self.submit(Command::Download {
                        peer,
                        id,
                        cancel: receiver,
                    }) {
                        self.transfer_cancel = Some(cancel);
                    }
                }
            }
        }
        let newest = self.messages.last().map(|message| message.id);
        if let Some(max_id) = read
            && self.pending == 0
            && self.history_verified
            && !self.historical
            && read == newest
            && ui.ctx().input(|input| input.focused)
            && self.read != Some((peer.id, max_id))
            && self.read_in_flight.is_none()
            && self
                .read_retry_after
                .is_none_or(|retry| Instant::now() >= retry)
            && self.submit(Command::Read { peer, max_id })
        {
            self.read_in_flight = Some((peer.id, max_id));
        }
        if let Some(retry) = self
            .read_retry_after
            .filter(|retry| *retry > Instant::now())
        {
            ui.ctx()
                .request_repaint_after(retry.saturating_duration_since(Instant::now()));
        }
    }
}

fn dialog_menu(ui: &mut egui::Ui, dialog: &Dialog) -> Option<DialogAction> {
    let choices = [
        (
            if dialog.archived {
                "Вернуть из архива"
            } else {
                "В архив"
            },
            DialogAction::Archive(!dialog.archived),
        ),
        (
            if dialog.pinned {
                "Открепить"
            } else {
                "Закрепить"
            },
            DialogAction::Pin(!dialog.pinned),
        ),
        (
            if dialog.muted {
                "Включить уведомления"
            } else {
                "Отключить уведомления"
            },
            DialogAction::Mute(!dialog.muted),
        ),
        (
            if dialog.unread > 0 || dialog.unread_mark {
                "Прочитать"
            } else {
                "Отметить непрочитанным"
            },
            if dialog.unread > 0 || dialog.unread_mark {
                DialogAction::Read
            } else {
                DialogAction::Unread
            },
        ),
    ];
    for (label, action) in choices {
        if ui.button(label).clicked() {
            ui.close();
            return Some(action);
        }
    }
    None
}

// Telegram Desktop: dialogs/dialogs.style (62px row, 46px avatar).
fn dialog_row(
    ui: &mut egui::Ui,
    dialog: &Dialog,
    active: bool,
    draft: Option<&str>,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 62.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    let visual = ui.visuals();
    let fill = if active {
        theme::ACCENT
    } else if response.hovered() {
        visual.widgets.hovered.bg_fill
    } else {
        visual.panel_fill
    };
    painter.rect_filled(rect, 0.0, fill);
    let avatar = rect.left_top() + egui::vec2(33.0, 31.0);
    painter.circle_filled(avatar, 23.0, theme::ACCENT);
    let initials: String = dialog
        .title
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    painter.text(
        avatar,
        egui::Align2::CENTER_CENTER,
        initials,
        egui::FontId::proportional(17.0),
        egui::Color32::WHITE,
    );
    let foreground = if active {
        egui::Color32::WHITE
    } else {
        visual.text_color()
    };
    let secondary = if active {
        egui::Color32::from_rgb(230, 240, 250)
    } else {
        visual.weak_text_color()
    };
    let date = dialog.date.get(11..16).unwrap_or("");
    let marker = if dialog.unread > 0 {
        dialog.unread.min(999).to_string()
    } else if dialog.pinned {
        "•".into()
    } else if dialog.unread_mark {
        "●".into()
    } else {
        String::new()
    };
    let text_left = rect.left() + 68.0;
    let text_width = (rect.right() - text_left - 62.0).max(1.0);
    let text_painter = painter.with_clip_rect(egui::Rect::from_min_max(
        egui::pos2(text_left, rect.top()),
        egui::pos2(text_left + text_width, rect.bottom()),
    ));
    text_painter.text(
        egui::pos2(text_left, rect.top() + 10.0),
        egui::Align2::LEFT_TOP,
        if dialog.muted {
            format!("{} · без звука", dialog.title)
        } else {
            dialog.title.clone()
        },
        egui::FontId::proportional(14.0),
        foreground,
    );
    let preview = draft.map(|text| {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("Черновик: {line}")
    });
    text_painter.text(
        egui::pos2(text_left, rect.top() + 34.0),
        egui::Align2::LEFT_TOP,
        preview.as_deref().unwrap_or(&dialog.preview),
        egui::FontId::proportional(13.0),
        if preview.is_some() && !active {
            visual.error_fg_color
        } else {
            secondary
        },
    );
    painter.text(
        rect.right_top() + egui::vec2(-10.0, 10.0),
        egui::Align2::RIGHT_TOP,
        date,
        egui::FontId::proportional(12.0),
        secondary,
    );
    if !marker.is_empty() {
        let center = rect.right_bottom() + egui::vec2(-21.0, -17.0);
        painter.rect_filled(
            egui::Rect::from_center_size(center, egui::vec2(30.0, 19.0)),
            10.0,
            if active {
                egui::Color32::WHITE
            } else {
                theme::ACCENT
            },
        );
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            marker,
            egui::FontId::proportional(12.0),
            if active {
                theme::ACCENT
            } else {
                egui::Color32::WHITE
            },
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::accesskit::Role::Button,
            ui.is_enabled(),
            &dialog.title,
        )
    });
    response
}

enum MessageAction {
    Reply,
    Jump(i32),
    Edit,
    Delete,
    Download,
    Preview,
    Forward,
    Select,
    React(Option<&'static str>),
    Pin(bool),
}

// Layout reference: Telegram Desktop, Telegram/SourceFiles/ui/chat/chat.style.
fn message_bubble(
    ui: &mut egui::Ui,
    message: &ChatMessage,
    actions_enabled: bool,
    preview: Option<&egui::TextureHandle>,
    quote: Option<&str>,
    compact_time: bool,
) -> (bool, Option<MessageAction>) {
    let dark = ui.visuals().dark_mode;
    let fill = match (dark, message.outgoing) {
        (true, true) => egui::Color32::from_rgb(43, 82, 120),
        (true, false) => egui::Color32::from_rgb(24, 37, 51),
        (false, true) => egui::Color32::from_rgb(238, 255, 222),
        (false, false) => egui::Color32::WHITE,
    };
    let text_color = if dark {
        egui::Color32::from_rgb(245, 245, 245)
    } else {
        egui::Color32::from_rgb(24, 24, 24)
    };
    let date_color = if dark {
        egui::Color32::from_rgb(184, 203, 220)
    } else {
        egui::Color32::from_rgb(83, 105, 88)
    };
    let align = if message.outgoing {
        egui::Align::Max
    } else {
        egui::Align::Min
    };
    let width = (ui.available_width() - 34.0).clamp(1.0, 408.0);
    ui.with_layout(egui::Layout::top_down(align), |ui| {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(12)
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_max_width(width);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if !message.outgoing {
                        let sender = RichText::new(&message.sender).strong();
                        ui.label(sender.color(text_color));
                    }
                    if message.forwarded {
                        ui.label(
                            RichText::new("Пересланное сообщение")
                                .color(date_color)
                                .size(12.0),
                        );
                    }
                    if message.pinned {
                        ui.label(RichText::new("Закреплено").color(date_color).size(12.0));
                    }
                    let mut action = None;
                    if let Some(id) = message.reply_to {
                        let quote: String = quote
                            .unwrap_or("Ответ на сообщение")
                            .chars()
                            .take(100)
                            .collect();
                        if ui
                            .add_enabled(
                                actions_enabled,
                                egui::Button::new(
                                    RichText::new(quote).size(12.0).color(date_color),
                                )
                                .wrap(),
                            )
                            .clicked()
                        {
                            action = Some(MessageAction::Jump(id));
                        }
                    }
                    let response = ui.add(
                        egui::Label::new(RichText::new(&message.text).color(text_color))
                            .wrap()
                            .selectable(true),
                    );
                    response.context_menu(|ui| {
                        if ui
                            .add_enabled(
                                actions_enabled && message.can_reply,
                                egui::Button::new("Ответить"),
                            )
                            .clicked()
                        {
                            action = Some(MessageAction::Reply);
                            ui.close();
                        }
                        if message.can_forward
                            && ui
                                .add_enabled(actions_enabled, egui::Button::new("Выбрать"))
                                .clicked()
                        {
                            action = Some(MessageAction::Select);
                            ui.close();
                        }
                        if message.can_forward
                            && ui
                                .add_enabled(actions_enabled, egui::Button::new("Переслать"))
                                .clicked()
                        {
                            action = Some(MessageAction::Forward);
                            ui.close();
                        }
                        if message.can_reply
                            && ui
                                .add_enabled(
                                    actions_enabled,
                                    egui::Button::new(if message.pinned {
                                        "Открепить сообщение"
                                    } else {
                                        "Закрепить сообщение"
                                    }),
                                )
                                .clicked()
                        {
                            action = Some(MessageAction::Pin(!message.pinned));
                            ui.close();
                        }
                        if message.can_reply {
                            ui.add_enabled_ui(actions_enabled, |ui| {
                                ui.label("Поставить одну реакцию");
                                ui.horizontal_wrapped(|ui| {
                                    for &emoji in QUICK_REACTIONS {
                                        if ui.button(emoji).clicked() {
                                            action = Some(MessageAction::React(Some(emoji)));
                                            ui.close();
                                        }
                                    }
                                });
                                if ui.button("Убрать мои реакции").clicked() {
                                    action = Some(MessageAction::React(None));
                                    ui.close();
                                }
                            });
                        }
                        if message.can_edit
                            && ui
                                .add_enabled(actions_enabled, egui::Button::new("Изменить"))
                                .clicked()
                        {
                            action = Some(MessageAction::Edit);
                            ui.close();
                        }
                        if message.can_delete
                            && ui
                                .add_enabled(actions_enabled, egui::Button::new("Удалить"))
                                .clicked()
                        {
                            action = Some(MessageAction::Delete);
                            ui.close();
                        }
                    });
                    if message.can_preview {
                        if let Some(texture) = preview {
                            ui.add(
                                egui::Image::new((texture.id(), texture.resolution_vec2()))
                                    .max_width(width)
                                    .max_height(280.0),
                            );
                        } else if ui
                            .add_enabled(actions_enabled, egui::Button::new("Показать фото"))
                            .clicked()
                        {
                            action = Some(MessageAction::Preview);
                        }
                    }
                    if message.can_download
                        && ui
                            .add_enabled(actions_enabled, egui::Button::new("Скачать"))
                            .on_hover_text("Сохранить в папку загрузок")
                            .clicked()
                    {
                        action = Some(MessageAction::Download);
                    }
                    if !message.reactions.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for reaction in &message.reactions {
                                let color = if reaction.chosen {
                                    theme::ACCENT
                                } else {
                                    date_color
                                };
                                ui.label(
                                    RichText::new(format!("{} {}", reaction.label, reaction.count))
                                        .color(color),
                                );
                            }
                        });
                    }
                    let time = if compact_time {
                        message.date.get(11..16).unwrap_or(&message.date)
                    } else {
                        &message.date
                    };
                    let date = if message.edited {
                        format!("изменено · {time}")
                    } else {
                        time.to_owned()
                    };
                    ui.label(RichText::new(date).size(11.0).color(date_color));
                    (ui.is_rect_visible(response.rect), action)
                })
                .inner
            })
            .inner
    })
    .inner
}
