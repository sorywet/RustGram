// SPDX-License-Identifier: GPL-3.0-only
mod chat;
mod devices;
mod login;
mod qr;
mod settings;
mod theme;

use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};

use eframe::egui::{self, RichText};
use grammers_session::types::{PeerId, PeerRef};
use zeroize::{Zeroize, Zeroizing};

use crate::{backend::Backend, model::*};

#[derive(Default)]
struct AttachmentDraft {
    path: String,
    photo: bool,
}

struct BrowseState {
    peer: PeerId,
    kind: BrowseKind,
    messages: Vec<ChatMessage>,
    loaded: bool,
    more: bool,
}

struct FolderEditor {
    edit: FolderEdit,
    query: String,
}

struct ForwardDraft {
    source: PeerRef,
    ids: Vec<i32>,
    query: String,
    destination: Option<PeerRef>,
}

struct ChatTarget {
    peer: PeerRef,
    external: Option<(String, bool, i32)>,
}

struct EditDraft {
    id: i32,
    original: String,
    text: String,
}

pub struct RustGram {
    backend: Backend,
    stage: Stage,
    account_identity: Option<PeerId>,
    devices: Option<devices::DevicesWindow>,
    devices_notice: bool,
    reconnect_attempt: usize,
    reconnect_at: Option<Instant>,
    pending: usize,
    login_after_connect: Option<Command>,
    pending_chat: Option<ChatTarget>,
    logout_confirmation: bool,
    focus_composer: bool,
    error: Option<String>,
    focus_login: bool,
    intro: bool,
    configure: bool,
    proxy_dialog: Option<settings::ProxyEditor>,
    proxy_error: Option<String>,
    proxy_probe: Option<settings::ProxyProbe>,
    proxy_probe_result: Option<settings::ProxyProbeResult>,
    connection_check: Option<(&'static str, u128)>,
    qr: Option<qr::LoginCode>,
    api_id: String,
    api_hash: Zeroizing<String>,
    phone: Zeroizing<String>,
    calling_code: String,
    country_iso: String,
    country_search: String,
    code: Zeroizing<String>,
    password: Zeroizing<String>,
    dialogs: Vec<Dialog>,
    dialogs_loaded: bool,
    folders: Vec<ChatFolder>,
    folder_id: Option<i32>,
    folder_editor: Option<FolderEditor>,
    archive_view: bool,
    dialog_search: String,
    message_search: Option<String>,
    search_results: Option<(String, Vec<ChatMessage>)>,
    browse: Option<BrowseState>,
    resume_anchor: Option<(PeerId, i32)>,
    attention_enabled: bool,
    last_attention: Option<Instant>,
    selected: Option<PeerRef>,
    external_title: Option<String>,
    external_writable: bool,
    global_search: bool,
    global_results: Option<(String, Vec<GlobalHit>)>,
    messages: Vec<ChatMessage>,
    history_verified: bool,
    historical: bool,
    newer_available: bool,
    scroll_target: Option<i32>,
    drafts: HashMap<PeerId, String>,
    attachments: HashMap<PeerId, AttachmentDraft>,
    transfer_progress: Option<(usize, Option<usize>)>,
    upload_progress: Option<(usize, usize)>,
    upload_committing: bool,
    transfer_cancel: Option<tokio::sync::oneshot::Sender<()>>,
    previews: HashMap<(PeerId, i32), egui::TextureHandle>,
    preview_context: egui::Context,
    notice: Option<String>,
    reply_targets: HashMap<PeerId, i32>,
    edits: HashMap<PeerId, EditDraft>,
    delete_confirmation: Option<(PeerId, i32)>,
    forward_draft: Option<ForwardDraft>,
    selecting: bool,
    selected_messages: BTreeSet<i32>,
    dirty: bool,
    dialogs_dirty: bool,
    reload_history: bool,
    older_available: bool,
    read: Option<(PeerId, i32)>,
    read_in_flight: Option<(PeerId, i32)>,
    read_retry_after: Option<Instant>,
    last_typing: Option<Instant>,
}

impl RustGram {
    pub fn new(context: &egui::Context) -> Self {
        let mut app = Self::empty(context);
        if let (Some(id), Some(hash)) = (
            option_env!("RUSTGRAM_API_ID"),
            option_env!("RUSTGRAM_API_HASH"),
        ) {
            app.api_id = id.to_owned();
            app.api_hash = Zeroizing::new(hash.to_owned());
        }
        match crate::settings::load() {
            Ok(Some(credentials)) => {
                app.api_id = credentials.api_id.to_string();
                app.api_hash = credentials.api_hash;
            }
            Ok(None) => {}
            Err(error) => app.error = Some(error.to_string()),
        }
        if let (Ok(id), Ok(hash)) = (std::env::var("TG_ID"), std::env::var("TG_HASH")) {
            app.api_id = id;
            app.api_hash = Zeroizing::new(hash);
        }
        if let Ok(credentials) = Credentials::parse(&app.api_id, &app.api_hash) {
            app.intro = false;
            app.submit(Command::Connect(credentials));
        }
        app
    }

    fn empty(context: &egui::Context) -> Self {
        theme::apply(context);
        Self {
            backend: Backend::spawn(context.clone()),
            stage: Stage::Setup,
            account_identity: None,
            devices: None,
            devices_notice: false,
            reconnect_attempt: 0,
            reconnect_at: None,
            pending: 0,
            login_after_connect: None,
            pending_chat: None,
            logout_confirmation: false,
            focus_composer: false,
            error: None,
            focus_login: false,
            intro: true,
            configure: false,
            proxy_dialog: None,
            proxy_error: None,
            proxy_probe: None,
            proxy_probe_result: None,
            connection_check: None,
            qr: None,
            api_id: String::new(),
            api_hash: Zeroizing::new(String::new()),
            phone: Zeroizing::new(String::new()),
            calling_code: "+7".into(),
            country_iso: "RU".into(),
            country_search: String::new(),
            code: Zeroizing::new(String::new()),
            password: Zeroizing::new(String::new()),
            dialogs: Vec::new(),
            dialogs_loaded: false,
            folders: Vec::new(),
            folder_id: None,
            folder_editor: None,
            archive_view: false,
            dialog_search: String::new(),
            message_search: None,
            search_results: None,
            browse: None,
            resume_anchor: None,
            attention_enabled: true,
            last_attention: None,
            selected: None,
            external_title: None,
            external_writable: false,
            global_search: false,
            global_results: None,
            messages: Vec::new(),
            history_verified: false,
            historical: false,
            newer_available: false,
            scroll_target: None,
            drafts: HashMap::new(),
            attachments: HashMap::new(),
            transfer_progress: None,
            upload_progress: None,
            upload_committing: false,
            transfer_cancel: None,
            previews: HashMap::new(),
            preview_context: context.clone(),
            notice: None,
            reply_targets: HashMap::new(),
            edits: HashMap::new(),
            delete_confirmation: None,
            forward_draft: None,
            selecting: false,
            selected_messages: BTreeSet::new(),
            dirty: false,
            dialogs_dirty: false,
            reload_history: false,
            older_available: true,
            read: None,
            read_in_flight: None,
            read_retry_after: None,
            last_typing: None,
        }
    }

    fn clear_selection(&mut self) {
        self.selecting = false;
        self.selected_messages.clear();
    }

    fn request_chat(&mut self, peer: PeerRef, external: Option<(String, bool, i32)>) {
        if self.pending != 0 {
            return;
        }
        let command = match &external {
            Some((_, _, id)) => Command::Navigate {
                peer,
                direction: HistoryDirection::Around(*id),
            },
            None => Command::History { peer, before: None },
        };
        self.error = None;
        if self.submit(command) {
            self.pending_chat = Some(ChatTarget { peer, external });
        }
    }

    fn activate_chat(&mut self, target: ChatTarget) {
        self.selected = Some(target.peer);
        self.clear_selection();
        self.forward_draft = None;
        self.browse = None;
        self.resume_anchor = None;
        self.message_search = None;
        self.search_results = None;
        self.delete_confirmation = None;
        self.messages.clear();
        self.history_verified = false;
        self.read = None;
        self.read_retry_after = None;
        self.last_typing = None;
        self.scroll_target = None;
        self.newer_available = false;
        self.older_available = false;
        self.focus_composer = true;
        self.historical = target.external.is_some();
        if let Some((title, writable, _)) = target.external {
            self.external_title = Some(title);
            self.external_writable = writable;
            self.global_search = false;
            self.global_results = None;
        } else {
            self.external_title = None;
            self.external_writable = false;
        }
    }

    fn schedule_reconnect(&mut self) {
        const DELAYS: [u64; 5] = [5, 10, 20, 40, 60];
        self.reconnect_at = if self.account_identity.is_some() {
            DELAYS
                .get(self.reconnect_attempt)
                .map(|seconds| Instant::now() + Duration::from_secs(*seconds))
        } else {
            None
        };
    }

    fn resume_session(&mut self) -> bool {
        let Some(identity) = self.account_identity else {
            return false;
        };
        let Ok(credentials) = Credentials::parse(&self.api_id, &self.api_hash) else {
            return false;
        };
        self.submit(Command::Resume(credentials, identity))
    }

    fn submit(&mut self, command: Command) -> bool {
        let background = matches!(command, Command::Typing(_) | Command::Read { .. });
        if matches!(
            command,
            Command::Connect(_) | Command::Resume(..) | Command::Reconnect
        ) {
            self.connection_check = None;
            self.reconnect_at = None;
        }
        match self.backend.commands.try_send(command) {
            Ok(()) => {
                if !background {
                    self.pending += 1;
                }
                true
            }
            Err(_) => {
                self.error = Some("Сетевой поток занят или остановлен. Повторите действие или перезапустите RustGram.".into());
                false
            }
        }
    }

    fn apply_event(&mut self, event: Event) {
        match event {
            Event::ConnectionChecked { mode, elapsed_ms } => {
                self.connection_check = Some((mode, elapsed_ms));
            }
            Event::AccountIdentity(identity) => {
                if self.account_identity.is_some_and(|old| old != identity) {
                    self.apply_event(Event::LoggedOut);
                }
                self.account_identity = Some(identity);
            }
            Event::SessionExpired => {
                self.apply_event(Event::LoggedOut);
                self.intro = false;
                self.error =
                    Some("Сессия недействительна или аккаунт изменился. Войдите заново.".into());
            }
            Event::Stage(stage) => {
                self.stage = stage;
                self.focus_login = true;
                self.intro = false;
                if stage != Stage::Qr {
                    self.qr = None;
                }
                self.error = None;
                if stage == Stage::Phone {
                    self.code.zeroize();
                    self.password.zeroize();
                }
                if stage == Stage::Ready {
                    self.configure = false;
                    self.dialogs_loaded = false;
                    self.history_verified = false;
                    self.login_after_connect = None;
                    self.logout_confirmation = false;
                    self.reconnect_attempt = 0;
                    self.reconnect_at = None;
                    self.read = None;
                    self.read_in_flight = None;
                    self.read_retry_after = None;
                    self.phone.zeroize();
                    self.code.zeroize();
                    self.password.zeroize();
                    self.resume_anchor =
                        self.selected.filter(|_| self.historical).and_then(|peer| {
                            self.messages
                                .get(self.messages.len() / 2)
                                .map(|message| (peer.id, message.id))
                        });
                    // Keep the previous history visible until its replacement arrives.
                    // It must not be used for read receipts or message actions yet.
                    self.browse = None;
                    self.reload_history = self.selected.is_some();
                }
            }
            Event::QrCode { url, expires } => match qr::LoginCode::new(&url, expires) {
                Ok(code) => self.qr = Some(code),
                Err(_) => self.error = Some("Не удалось сформировать QR-код входа.".into()),
            },
            Event::LoginCancelled => {
                self.login_after_connect = None;
                self.connection_check = None;
                self.stage = Stage::Setup;
                self.pending = 0;
                self.qr = None;
                self.error = None;
                self.intro = true;
                self.code.zeroize();
                self.password.zeroize();
            }
            Event::Done => {
                self.pending = self.pending.saturating_sub(1);
                if self.pending == 0 {
                    self.pending_chat = None;
                    if let Some(command) = self.login_after_connect.take()
                        && self.stage == Stage::Phone
                    {
                        self.submit(command);
                    }
                }
                self.transfer_progress = None;
                self.upload_progress = None;
                self.upload_committing = false;
                self.transfer_cancel = None;
            }
            Event::TransferProgress { bytes, total } => {
                self.transfer_progress = Some((bytes, total));
            }
            Event::UploadProgress { bytes, total } => {
                self.upload_progress = Some((bytes, total));
            }
            Event::UploadCommitting => {
                self.transfer_cancel = None;
                self.upload_committing = true;
            }
            Event::PhotoPreview { peer, id, image } => {
                if self.previews.len() >= 24
                    && !self.previews.contains_key(&(peer, id))
                    && let Some(key) = self.previews.keys().next().copied()
                {
                    self.previews.remove(&key);
                }
                let texture = self.preview_context.load_texture(
                    format!("preview-{id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.previews.insert((peer, id), texture);
            }
            Event::DownloadCancelled => {
                self.notice = Some("Передача отменена.".into());
            }
            Event::Downloaded { path } => {
                self.notice = Some(format!("Файл сохранён: {}", path.display()));
            }
            Event::Error(error) => self.error = Some(error),
            Event::FolderSaved { id } => {
                if self
                    .folder_editor
                    .as_ref()
                    .is_some_and(|editor| editor.edit.id == id)
                {
                    self.folder_editor = None;
                }
                self.notice = Some("Папка сохранена.".into());
            }
            Event::Folders(folders) => {
                if self
                    .folder_id
                    .is_some_and(|id| !folders.iter().any(|folder| folder.id == id))
                {
                    self.folder_id = None;
                }
                self.folders = folders;
            }
            Event::DialogsChanged => self.dialogs_dirty = true,
            Event::DialogManaged { peer, action } => {
                if matches!(action, DialogAction::Unread)
                    && self.selected.is_some_and(|selected| selected.id == peer)
                {
                    self.selected = None;
                    self.external_title = None;
                    self.history_verified = false;
                    self.clear_selection();
                    self.browse = None;
                    self.messages.clear();
                    self.message_search = None;
                    self.search_results = None;
                    self.delete_confirmation = None;
                    self.read = None;
                }
            }
            Event::Devices { sessions, ttl_days } => {
                self.devices_notice = sessions.iter().any(|session| session.unconfirmed);
                if let Some(window) = &mut self.devices {
                    window.sessions = Some(sessions);
                    window.ttl_days = ttl_days;
                    window.confirmation = None;
                }
            }
            Event::DevicesChanged => {
                self.devices_notice = true;
                if let Some(window) = &mut self.devices {
                    window.sessions = None;
                    window.confirmation = None;
                }
            }
            Event::DeviceManaged { hash, action } => {
                if let Some(window) = &mut self.devices {
                    window.confirmation = None;
                    if let Some(sessions) = &mut window.sessions {
                        if action == DeviceAction::Revoke {
                            sessions.retain(|session| session.hash != hash);
                        } else if let Some(session) =
                            sessions.iter_mut().find(|session| session.hash == hash)
                        {
                            session.unconfirmed = false;
                        }
                    }
                }
                self.notice = Some(
                    match action {
                        DeviceAction::Revoke => "Сессия завершена.",
                        DeviceAction::Confirm => "Сессия подтверждена.",
                    }
                    .into(),
                );
            }
            Event::IncomingAttention(peer) => {
                if self.attention_enabled
                    && self.stage == Stage::Ready
                    && !self.preview_context.input(|input| input.focused)
                    && self
                        .dialogs
                        .iter()
                        .any(|dialog| dialog.peer.id == peer && !dialog.muted && !dialog.self_chat)
                    && self
                        .last_attention
                        .is_none_or(|last| last.elapsed() >= Duration::from_secs(5))
                {
                    self.preview_context.send_viewport_cmd(
                        egui::ViewportCommand::RequestUserAttention(
                            egui::UserAttentionType::Informational,
                        ),
                    );
                    self.last_attention = Some(Instant::now());
                }
            }
            Event::Dialogs(dialogs) => {
                self.dialogs_loaded = true;
                self.dialogs = dialogs;
                let unread: i64 = self
                    .dialogs
                    .iter()
                    .filter(|dialog| !dialog.muted)
                    .map(|dialog| {
                        i64::from(dialog.unread.max(0).max(i32::from(dialog.unread_mark)))
                    })
                    .sum();
                self.preview_context
                    .send_viewport_cmd(egui::ViewportCommand::Title(if unread == 0 {
                        "RustGram".into()
                    } else {
                        format!("RustGram ({unread})")
                    }));
                if self.external_title.is_none()
                    && self.selected.is_some_and(|peer| {
                        !self.dialogs.iter().any(|dialog| dialog.peer.id == peer.id)
                    })
                {
                    self.selected = None;
                    self.history_verified = false;
                    self.clear_selection();
                    self.browse = None;
                    self.messages.clear();
                    self.message_search = None;
                    self.search_results = None;
                    self.delete_confirmation = None;
                }
            }
            Event::History {
                peer,
                mut messages,
                older,
            } if self.selected.is_some_and(|selected| selected.id == peer)
                || (!older
                    && self.pending_chat.as_ref().is_some_and(|target| {
                        target.peer.id == peer && target.external.is_none()
                    })) =>
            {
                if !older
                    && self
                        .pending_chat
                        .as_ref()
                        .is_some_and(|target| target.peer.id == peer && target.external.is_none())
                    && let Some(target) = self.pending_chat.take()
                {
                    self.activate_chat(target);
                }
                self.older_available = messages.len() == PAGE_SIZE;
                if older {
                    self.scroll_target = self.messages.first().map(|message| message.id);
                    messages.retain(|message| {
                        !self
                            .messages
                            .iter()
                            .any(|existing| existing.id == message.id)
                    });
                    messages.append(&mut self.messages);
                    if messages.len() > HISTORY_WINDOW {
                        messages.truncate(HISTORY_WINDOW);
                        self.newer_available = true;
                    }
                    self.historical = true;
                } else {
                    self.historical = false;
                    self.newer_available = false;
                    self.scroll_target = None;
                }
                self.messages = messages;
                if !older {
                    self.history_verified = true;
                }
                self.selected_messages.retain(|id| {
                    self.messages
                        .iter()
                        .any(|message| message.id == *id && message.can_forward)
                });
            }
            Event::HistoryWindow {
                peer,
                direction,
                mut messages,
                older,
                newer,
            } if self.selected.is_some_and(|selected| selected.id == peer)
                || self.pending_chat.as_ref().is_some_and(|target| {
                    target.peer.id == peer
                        && target.external.as_ref().is_some_and(|(_, _, id)| {
                            matches!(direction, HistoryDirection::Around(anchor) if anchor == *id)
                        })
                }) =>
            {
                if self.pending_chat.as_ref().is_some_and(|target| {
                    target.peer.id == peer
                        && target.external.as_ref().is_some_and(|(_, _, id)| {
                            matches!(direction, HistoryDirection::Around(anchor) if anchor == *id)
                        })
                }) && let Some(target) = self.pending_chat.take()
                {
                    self.activate_chat(target);
                }
                match direction {
                    HistoryDirection::Around(id) => {
                        self.messages = messages;
                        self.older_available = older;
                        self.scroll_target = Some(id);
                        self.history_verified = true;
                        self.browse = None;
                        self.message_search = None;
                        self.search_results = None;
                    }
                    HistoryDirection::Newer(_) => {
                        self.scroll_target = messages.first().map(|message| message.id);
                        messages.retain(|message| {
                            !self
                                .messages
                                .iter()
                                .any(|existing| existing.id == message.id)
                        });
                        self.messages.append(&mut messages);
                        let excess = self.messages.len().saturating_sub(HISTORY_WINDOW);
                        if excess > 0 {
                            self.messages.drain(..excess);
                            self.older_available = true;
                        }
                    }
                }
                self.historical = true;
                self.newer_available = newer;
                self.selected_messages.retain(|id| {
                    self.messages
                        .iter()
                        .any(|message| message.id == *id && message.can_forward)
                });
            }
            Event::GlobalResults { query, hits }
                if self.global_search && self.dialog_search.trim() == query =>
            {
                self.global_results = Some((query, hits));
            }
            Event::BrowseResults {
                peer,
                kind,
                before,
                mut messages,
            } => {
                if let Some(browse) = &mut self.browse
                    && browse.peer == peer
                    && browse.kind == kind
                    && (before.is_none()
                        || browse.messages.last().map(|message| message.id) == before)
                {
                    browse.more = messages.len() == PAGE_SIZE;
                    if before.is_none() {
                        browse.messages.clear();
                    }
                    messages
                        .retain(|message| !browse.messages.iter().any(|old| old.id == message.id));
                    browse.messages.append(&mut messages);
                    browse.loaded = true;
                    // Retain a bounded list; the next page can still be fetched from the last ID.
                    let excess = browse.messages.len().saturating_sub(HISTORY_WINDOW);
                    if excess > 0 {
                        browse.messages.drain(..excess);
                    }
                }
            }
            Event::SearchResults {
                peer,
                query,
                messages,
            } if self.selected.is_some_and(|selected| selected.id == peer)
                && self.message_search.as_deref().map(str::trim) == Some(query.as_str()) =>
            {
                self.search_results = Some((query, messages));
            }
            Event::Sent { peer, message } => {
                if let Some(draft) = self.drafts.get_mut(&peer) {
                    draft.zeroize();
                }
                self.reply_targets.remove(&peer);
                self.attachments.remove(&peer);
                if self.selected.is_some_and(|selected| selected.id == peer) {
                    self.focus_composer = true;
                    if self.history_verified && !self.historical {
                        match self
                            .messages
                            .binary_search_by_key(&message.id, |item| item.id)
                        {
                            Ok(index) => self.messages[index] = message,
                            Err(index) => self.messages.insert(index, message),
                        }
                        let excess = self.messages.len().saturating_sub(HISTORY_WINDOW);
                        if excess > 0 {
                            self.messages.drain(..excess);
                            self.older_available = true;
                        }
                    } else if self.historical {
                        self.notice = Some("Сообщение отправлено. Откройте последние сообщения.".into());
                    }
                }
            }
            Event::Edited { peer, id } => {
                if self.edits.get(&peer).is_some_and(|edit| edit.id == id) {
                    self.edits.remove(&peer);
                }
            }
            Event::Forwarded {
                peer,
                ids,
                confirmed,
            } => {
                if self
                    .forward_draft
                    .as_ref()
                    .is_some_and(|draft| draft.source.id == peer && draft.ids == ids)
                {
                    self.forward_draft = None;
                }
                if self.selected.is_some_and(|selected| selected.id == peer) {
                    self.clear_selection();
                }
                self.notice = Some(if confirmed == ids.len() {
                    format!("Переслано сообщений: {confirmed}.")
                } else {
                    format!(
                        "Telegram вернул {confirmed} из {} сообщений. Проверьте чат назначения перед повтором.",
                        ids.len()
                    )
                });
            }
            Event::Deleted { peer, id } => {
                if self.selected.is_some_and(|selected| selected.id == peer) {
                    self.selected_messages.remove(&id);
                }
                if self
                    .forward_draft
                    .as_ref()
                    .is_some_and(|draft| draft.source.id == peer && draft.ids.contains(&id))
                {
                    self.forward_draft = None;
                }
                self.previews.remove(&(peer, id));
                if self.selected.is_some_and(|selected| selected.id == peer) {
                    self.messages.retain(|message| message.id != id);
                }
                if self.reply_targets.get(&peer) == Some(&id) {
                    self.reply_targets.remove(&peer);
                }
                if self.edits.get(&peer).is_some_and(|edit| edit.id == id) {
                    self.edits.remove(&peer);
                }
                if self.delete_confirmation == Some((peer, id)) {
                    self.delete_confirmation = None;
                }
            }
            Event::MessageUpdated {
                peer,
                message,
                edited,
            } => {
                self.dialogs_dirty = true;
                self.global_results = None;
                if let Some(browse) = &mut self.browse
                    && browse.peer == peer
                {
                    browse.loaded = false;
                    browse.messages.clear();
                }
                if self.selected.is_some_and(|selected| selected.id == peer) {
                    self.search_results = None;
                    self.previews.remove(&(peer, message.id));
                    if let Some(existing) =
                        self.messages.iter_mut().find(|item| item.id == message.id)
                    {
                        if !message.can_forward {
                            self.selected_messages.remove(&message.id);
                        }
                        *existing = message;
                    } else if !edited && !self.historical {
                        // Reload latest history instead of assuming this event fills every gap.
                        self.dirty = true;
                    }
                }
            }
            Event::RemoteDeleted { channel_id, ids } => {
                use grammers_session::types::PeerKind;
                let matches_peer = |peer: PeerId| match channel_id {
                    Some(channel) => {
                        peer.kind() == PeerKind::Channel && peer.bare_id() == Some(channel)
                    }
                    None => peer.kind() != PeerKind::Channel,
                };
                if self.forward_draft.as_ref().is_some_and(|draft| {
                    matches_peer(draft.source.id) && draft.ids.iter().any(|id| ids.contains(id))
                }) {
                    self.forward_draft = None;
                }
                self.previews
                    .retain(|(peer, id), _| !matches_peer(*peer) || !ids.contains(id));
                self.reply_targets
                    .retain(|peer, id| !matches_peer(*peer) || !ids.contains(id));
                self.edits
                    .retain(|peer, draft| !matches_peer(*peer) || !ids.contains(&draft.id));
                if self
                    .delete_confirmation
                    .is_some_and(|(peer, id)| matches_peer(peer) && ids.contains(&id))
                {
                    self.delete_confirmation = None;
                }
                if self
                    .selected
                    .is_some_and(|selected| matches_peer(selected.id))
                {
                    self.messages.retain(|message| !ids.contains(&message.id));
                    self.selected_messages.retain(|id| !ids.contains(id));
                    self.search_results = None;
                    self.dirty |= !self.historical;
                }
                self.global_results = None;
                if let Some(browse) = &mut self.browse
                    && matches_peer(browse.peer)
                {
                    browse.messages.retain(|message| !ids.contains(&message.id));
                }
                self.dialogs_dirty = true;
            }
            Event::ReadResult {
                peer,
                max_id,
                confirmed,
            } => {
                if self.read_in_flight == Some((peer, max_id)) {
                    self.read_in_flight = None;
                    if confirmed {
                        self.read = Some((peer, max_id));
                        self.read_retry_after = None;
                    } else {
                        self.read_retry_after = Some(Instant::now() + Duration::from_secs(5));
                        self.reload_history =
                            self.selected.is_some_and(|selected| selected.id == peer)
                                && !self.historical;
                    }
                }
            }
            Event::Changed => {
                if let Some(browse) = &mut self.browse {
                    browse.loaded = false;
                    browse.messages.clear();
                }
                self.previews.clear();
                self.dirty = true;
                self.search_results = None;
            }
            Event::LoggedOut => {
                self.login_after_connect = None;
                self.pending_chat = None;
                self.logout_confirmation = false;
                self.browse = None;
                self.resume_anchor = None;
                self.last_attention = None;
                self.preview_context
                    .send_viewport_cmd(egui::ViewportCommand::Title("RustGram".into()));
                self.account_identity = None;
                self.devices = None;
                self.devices_notice = false;
                self.reconnect_attempt = 0;
                self.reconnect_at = None;
                self.forward_draft = None;
                self.clear_selection();
                self.read = None;
                self.read_in_flight = None;
                self.read_retry_after = None;
                self.previews.clear();
                self.connection_check = None;
                self.stage = Stage::Setup;
                self.pending = 0;
                self.qr = None;
                self.dialogs.clear();
                self.dialogs_loaded = false;
                self.history_verified = false;
                self.focus_composer = false;
                self.folders.clear();
                self.folder_editor = None;
                self.folder_id = None;
                self.archive_view = false;
                self.dialogs_dirty = false;
                self.dialog_search.clear();
                self.message_search = None;
                self.search_results = None;
                self.global_results = None;
                self.global_search = false;
                self.messages.clear();
                self.selected = None;
                self.external_title = None;
                self.historical = false;
                self.newer_available = false;
                self.scroll_target = None;
                for draft in self.drafts.values_mut() {
                    draft.zeroize();
                }
                self.drafts.clear();
                self.attachments.clear();
                self.transfer_progress = None;
                self.upload_progress = None;
                self.upload_committing = false;
                self.transfer_cancel = None;
                self.notice = None;
                self.reply_targets.clear();
                self.edits.clear();
                self.delete_confirmation = None;
                self.dirty = false;
                self.reload_history = false;
                self.phone.zeroize();
                self.code.zeroize();
                self.password.zeroize();
            }
            Event::Reconnect => {
                self.history_verified = false;
                self.dialogs_loaded = false;
                self.code.zeroize();
                self.password.zeroize();
                self.login_after_connect = None;
                self.pending_chat = None;
                self.logout_confirmation = false;
                self.devices = None;
                self.clear_selection();
                self.forward_draft = None;
                self.message_search = None;
                self.search_results = None;
                self.stage = Stage::Setup;
                self.pending = 0;
                self.qr = None;
                self.delete_confirmation = None;
                if self.account_identity.is_some() {
                    self.reconnect_attempt = 0;
                    if !self.resume_session() {
                        self.schedule_reconnect();
                    }
                } else {
                    self.connect_after_proxy_change();
                }
            }
            Event::Disconnected => {
                self.history_verified = false;
                self.dialogs_loaded = false;
                self.code.zeroize();
                self.password.zeroize();
                self.login_after_connect = None;
                self.pending_chat = None;
                self.logout_confirmation = false;
                self.devices = None;
                self.clear_selection();
                self.forward_draft = None;
                self.read_in_flight = None;
                self.read_retry_after = None;
                self.previews.clear();
                self.transfer_progress = None;
                self.upload_progress = None;
                self.upload_committing = false;
                self.transfer_cancel = None;
                self.connection_check = None;
                self.message_search = None;
                self.search_results = None;
                self.delete_confirmation = None;
                self.stage = Stage::Setup;
                self.pending = 0;
                self.qr = None;
                self.schedule_reconnect();
            }
            _ => {}
        }
    }

    fn receive(&mut self, context: &egui::Context) {
        while let Ok(event) = self.backend.events.try_recv() {
            self.apply_event(event);
        }
        if self.backend.events.is_closed() {
            self.history_verified = false;
            self.dialogs_loaded = false;
            self.code.zeroize();
            self.password.zeroize();
            self.login_after_connect = None;
            self.pending_chat = None;
            self.logout_confirmation = false;
            self.previews.clear();
            self.transfer_progress = None;
            self.upload_progress = None;
            self.upload_committing = false;
            self.transfer_cancel = None;
            self.connection_check = None;
            self.stage = Stage::Setup;
            self.pending = 0;
            self.qr = None;
            self.error
                .get_or_insert_with(|| "Сетевой поток остановлен. Повторите подключение.".into());
            self.backend = Backend::spawn(context.clone());
            self.schedule_reconnect();
        }
        if self.pending == 0
            && self.stage == Stage::Setup
            && let Some(at) = self.reconnect_at
        {
            if Instant::now() >= at {
                self.reconnect_at = None;
                self.reconnect_attempt += 1;
                if !self.resume_session() {
                    self.schedule_reconnect();
                }
            } else {
                context.request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
        if self.pending == 0 && self.stage == Stage::Ready {
            if self.reload_history {
                self.reload_history = false;
                if let Some(peer) = self.selected {
                    if let Some((id, anchor)) = self.resume_anchor.take()
                        && id == peer.id
                    {
                        self.submit(Command::Navigate {
                            peer,
                            direction: HistoryDirection::Around(anchor),
                        });
                    } else if !self.history_verified
                        || !self.historical
                        || self.messages.is_empty()
                    {
                        self.submit(Command::History { peer, before: None });
                    }
                }
            } else if self.dirty || self.dialogs_dirty {
                self.reload_history = self.dirty && self.selected.is_some() && !self.historical;
                self.dirty = false;
                self.dialogs_dirty = false;
                self.submit(Command::RefreshDialogs);
            }
        }
    }
}

impl eframe::App for RustGram {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.receive(ui.ctx());
        if self.stage == Stage::Ready {
            egui::Panel::top("status").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.menu_button("☰", |ui| {
                        if ui
                            .add_enabled(self.pending == 0, egui::Button::new("Устройства"))
                            .clicked()
                        {
                            self.open_devices();
                            ui.close();
                        }
                        if ui.button("Прокси").clicked() {
                            self.open_proxy_settings();
                            ui.close();
                        }
                        ui.checkbox(&mut self.attention_enabled, "Сигнал в панели задач");
                        ui.separator();
                        if ui
                            .add_enabled(self.pending == 0, egui::Button::new("Выйти из аккаунта"))
                            .clicked()
                        {
                            self.logout_confirmation = true;
                            ui.close();
                        }
                    });
                    ui.strong("RustGram");
                    if self.devices_notice
                        && ui
                            .add_enabled(
                                self.pending == 0,
                                egui::Button::new("Проверьте устройства"),
                            )
                            .clicked()
                    {
                        self.open_devices();
                    }
                    if ui.button("Прокси").clicked() {
                        self.open_proxy_settings();
                    }
                    if self.pending > 0 {
                        ui.spinner();
                        ui.label("Запрос к Telegram…");
                    }
                });
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if self.transfer_cancel.is_some()
                    && ui.button("Отменить передачу").clicked()
                    && let Some(cancel) = self.transfer_cancel.take()
                {
                    let _ = cancel.send(());
                }
                if self.upload_committing {
                    ui.label("Ожидание подтверждения отправки Telegram…");
                } else if let Some((bytes, total)) = self.upload_progress {
                    ui.label(format!(
                        "Подтверждено Telegram: {} / {} КиБ",
                        bytes / 1024,
                        total / 1024
                    ));
                    ui.add(egui::ProgressBar::new(bytes as f32 / total.max(1) as f32));
                }
                if let Some((bytes, total)) = self.transfer_progress {
                    ui.label(format!("Скачано: {} КиБ", bytes / 1024));
                    if let Some(total) = total.filter(|size| *size > 0) {
                        ui.add(egui::ProgressBar::new(bytes as f32 / total as f32));
                    }
                }
                if let Some(notice) = &self.notice {
                    let close = ui.horizontal_wrapped(|ui| {
                        ui.label(notice);
                        ui.button("×").clicked()
                    });
                    if close.inner {
                        self.notice = None;
                    }
                }
            });
        }
        if self.stage == Stage::Ready {
            egui::Panel::left("dialog_list")
                .default_size(280.0)
                .min_size(220.0)
                .max_size(400.0)
                .resizable(true)
                .show(ui, |ui| self.dialogs(ui));
            egui::CentralPanel::default().show(ui, |ui| self.conversation(ui));
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.account_identity.is_some() && self.stage == Stage::Setup {
                    ui.vertical_centered(|ui| {
                        ui.heading("Восстановление соединения");
                        if let Some(error) = &self.error {
                            ui.label(error);
                        }
                        if self.pending > 0 {
                            ui.spinner();
                        } else {
                            if let Some(at) = self.reconnect_at {
                                ui.label(format!(
                                    "Повтор через {} сек.",
                                    at.saturating_duration_since(Instant::now()).as_secs() + 1
                                ));
                                ui.ctx().request_repaint_after(Duration::from_secs(1));
                            }
                            if ui.button("Подключиться сейчас").clicked() {
                                self.reconnect_attempt = 0;
                                if !self.resume_session() {
                                    self.schedule_reconnect();
                                }
                            }
                            if ui.button("Прокси").clicked() {
                                self.open_proxy_settings();
                            }
                            if self.reconnect_at.is_some()
                                && ui.button("Остановить повторы").clicked()
                            {
                                self.reconnect_at = None;
                            }
                        }
                    });
                } else {
                    self.login(ui);
                }
            });
        }
        if self.stage == Stage::Ready && self.logout_confirmation {
            let mut open = true;
            egui::Window::new("Выйти из аккаунта?")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(
                        "Текущая сессия Telegram будет завершена, локальные черновики удалены.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Отмена").clicked() {
                            self.logout_confirmation = false;
                        }
                        if ui
                            .add_enabled(self.pending == 0, egui::Button::new("Выйти"))
                            .clicked()
                        {
                            self.error = None;
                            if self.submit(Command::Logout) {
                                self.logout_confirmation = false;
                            }
                        }
                    });
                });
            self.logout_confirmation &= open;
        }
        if self.proxy_dialog.is_some() {
            self.proxy_settings(ui.ctx());
        }
        if self.stage == Stage::Ready && self.devices.is_some() {
            self.devices_window(ui.ctx());
        }
        if self.stage == Stage::Ready && self.forward_draft.is_some() {
            self.forward_window(ui.ctx());
        }
        if self.stage == Stage::Ready && self.folder_editor.is_some() {
            self.folder_window(ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_peer(id: i64) -> PeerRef {
        PeerRef {
            id: PeerId::user(id).unwrap(),
            auth: Default::default(),
        }
    }

    fn test_message(id: i32) -> ChatMessage {
        ChatMessage {
            id,
            date: "2026-12-02T00:00:00Z".into(),
            sender: "Тестовый собеседник".into(),
            text: format!("Тестовое сообщение {id}"),
            outgoing: false,
            reply_to: None,
            edited: false,
            can_reply: true,
            can_edit: false,
            can_delete: false,
            can_download: false,
            can_preview: false,
            can_forward: true,
            forwarded: false,
            pinned: false,
            reactions: Vec::new(),
        }
    }

    #[test]
    fn incoming_events_cannot_starve_open_chat_refresh() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let (commands, mut receiver) = tokio::sync::mpsc::channel(16);
        let (_event_sender, events) = tokio::sync::mpsc::channel(32);
        app.backend = Backend { commands, events };
        app.stage = Stage::Ready;
        app.selected = Some(test_peer(1));
        app.reload_history = true;
        app.dirty = true;
        app.receive(&context);
        assert!(matches!(
            receiver.try_recv().unwrap(),
            Command::History { .. }
        ));
        app.apply_event(Event::Done);
        app.receive(&context);
        assert!(matches!(
            receiver.try_recv().unwrap(),
            Command::RefreshDialogs
        ));
    }

    #[test]
    fn status_requests_do_not_disable_input_or_complete_a_send() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let (commands, mut receiver) = tokio::sync::mpsc::channel(16);
        let (_event_sender, events) = tokio::sync::mpsc::channel(32);
        app.backend = Backend { commands, events };
        let peer = test_peer(1);
        assert!(app.submit(Command::Typing(peer)));
        assert_eq!(app.pending, 0);
        assert!(matches!(receiver.try_recv().unwrap(), Command::Typing(_)));
        assert!(app.submit(Command::Read { peer, max_id: 1 }));
        assert_eq!(app.pending, 0);
        assert!(matches!(receiver.try_recv().unwrap(), Command::Read { .. }));
        assert!(app.submit(Command::Send {
            peer,
            text: "Тест".into(),
            reply_to: None,
        }));
        assert_eq!(app.pending, 1);
        assert!(app.submit(Command::Typing(peer)));
        assert_eq!(app.pending, 1);
    }

    #[test]
    fn media_browser_rejects_stale_pages_and_keeps_history() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.messages = vec![test_message(12)];
        app.browse = Some(BrowseState {
            peer: peer.id,
            kind: BrowseKind::Pinned,
            messages: Vec::new(),
            loaded: false,
            more: false,
        });
        app.apply_event(Event::BrowseResults {
            peer: peer.id,
            kind: BrowseKind::Gif,
            before: None,
            messages: vec![test_message(9)],
        });
        assert!(!app.browse.as_ref().unwrap().loaded);
        app.apply_event(Event::BrowseResults {
            peer: peer.id,
            kind: BrowseKind::Pinned,
            before: None,
            messages: vec![test_message(10)],
        });
        app.apply_event(Event::BrowseResults {
            peer: peer.id,
            kind: BrowseKind::Pinned,
            before: Some(11),
            messages: vec![test_message(8)],
        });
        assert_eq!(app.browse.as_ref().unwrap().messages.len(), 1);
        assert_eq!(app.messages[0].id, 12);
    }

    #[test]
    fn reconnect_is_bounded_and_never_resends_drafts() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let (commands, mut receiver) = tokio::sync::mpsc::channel(16);
        let (_event_sender, events) = tokio::sync::mpsc::channel(32);
        app.backend = Backend { commands, events };
        app.api_id = "123".into();
        app.api_hash = Zeroizing::new("a".repeat(32));
        let peer = test_peer(1);
        app.account_identity = Some(peer.id);
        app.stage = Stage::Ready;
        app.drafts.insert(peer.id, "Черновик".into());
        app.apply_event(Event::Disconnected);
        assert!(app.reconnect_at.is_some());
        app.reconnect_at = Some(Instant::now());
        app.receive(&context);
        assert!(matches!(receiver.try_recv().unwrap(), Command::Resume(_, id) if id == peer.id));
        assert!(receiver.try_recv().is_err());
        assert_eq!(app.drafts[&peer.id], "Черновик");
        app.reconnect_attempt = 5;
        app.apply_event(Event::Disconnected);
        assert!(app.reconnect_at.is_none());
        app.apply_event(Event::SessionExpired);
        assert!(app.account_identity.is_none());
        assert!(app.drafts.is_empty());
    }

    #[test]
    fn failed_send_and_disconnect_preserve_draft_until_confirmation() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.drafts.insert(peer.id, "Не терять текст".into());
        app.read = Some((peer.id, 1));
        app.apply_event(Event::Error("Отправка не подтверждена".into()));
        app.apply_event(Event::Disconnected);
        assert_eq!(app.drafts[&peer.id], "Не терять текст");
        app.apply_event(Event::Stage(Stage::Ready));
        assert!(app.read.is_none());
        app.apply_event(Event::Sent {
            peer: peer.id,
            message: test_message(10),
        });
        assert!(app.drafts[&peer.id].is_empty());
        app.drafts.insert(peer.id, "Удалить при выходе".into());
        app.apply_event(Event::LoggedOut);
        assert!(app.drafts.is_empty());
        assert!(app.messages.is_empty());
    }

    #[test]
    fn reconnect_preserves_account_drafts_and_requests_new_connection() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let (commands, mut receiver) = tokio::sync::mpsc::channel(16);
        let (_event_sender, events) = tokio::sync::mpsc::channel(32);
        app.backend = Backend { commands, events };
        app.stage = Stage::Ready;
        app.api_id = "123".into();
        app.api_hash = Zeroizing::new("a".repeat(32));
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.drafts.insert(peer.id, "Черновик".into());
        app.reply_targets.insert(peer.id, 7);
        assert!(app.submit(Command::Reconnect));
        assert!(matches!(receiver.try_recv().unwrap(), Command::Reconnect));
        app.apply_event(Event::Reconnect);
        assert!(app.stage == Stage::Setup);
        assert_eq!(app.pending, 1);
        assert!(matches!(receiver.try_recv().unwrap(), Command::Connect(_)));
        assert_eq!(app.drafts[&peer.id], "Черновик");
        assert_eq!(app.reply_targets.get(&peer.id), Some(&7));
        app.apply_event(Event::Stage(Stage::Ready));
        assert!(app.reload_history);
    }

    #[test]
    fn upload_cancellation_preserves_attachment_and_committing_disables_cancel() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.attachments.insert(
            peer.id,
            AttachmentDraft {
                path: "photo.jpg".into(),
                photo: true,
            },
        );
        app.drafts.insert(peer.id, "Подпись".into());
        let (cancel, _receiver) = tokio::sync::oneshot::channel();
        app.transfer_cancel = Some(cancel);
        app.apply_event(Event::UploadProgress {
            bytes: 1024,
            total: 2048,
        });
        app.apply_event(Event::UploadCommitting);
        assert!(app.transfer_cancel.is_none() && app.upload_committing);
        app.apply_event(Event::DownloadCancelled);
        app.apply_event(Event::Done);
        assert!(app.upload_progress.is_none() && !app.upload_committing);
        assert!(app.attachments.contains_key(&peer.id));
        assert_eq!(app.drafts[&peer.id], "Подпись");
    }

    #[test]
    fn file_attachment_survives_failure_and_clears_on_confirmation() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        let other = test_peer(2);
        app.attachments.insert(
            peer.id,
            AttachmentDraft {
                path: "photo.jpg".into(),
                photo: true,
            },
        );
        app.drafts.insert(peer.id, "Подпись".into());
        app.apply_event(Event::Error("Ошибка".into()));
        app.apply_event(Event::Sent {
            peer: other.id,
            message: test_message(10),
        });
        assert!(app.attachments.contains_key(&peer.id));
        assert_eq!(app.drafts[&peer.id], "Подпись");
        app.apply_event(Event::Sent {
            peer: peer.id,
            message: test_message(10),
        });
        assert!(app.attachments.is_empty());
        assert!(app.drafts[&peer.id].is_empty());
    }

    #[test]
    fn remote_edits_and_deletions_update_historical_window_without_replacing_it() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.historical = true;
        app.messages = vec![test_message(7), test_message(8)];
        let mut edited = test_message(7);
        edited.text = "Изменено".into();
        app.apply_event(Event::MessageUpdated {
            peer: peer.id,
            message: edited,
            edited: true,
        });
        assert_eq!(app.messages[0].text, "Изменено");
        app.apply_event(Event::RemoteDeleted {
            channel_id: Some(1),
            ids: vec![7],
        });
        assert_eq!(app.messages.len(), 2);
        app.apply_event(Event::RemoteDeleted {
            channel_id: None,
            ids: vec![7],
        });
        assert_eq!(app.messages[0].id, 8);
        assert!(app.historical && !app.dirty);
    }

    #[test]
    fn forwarded_confirmation_does_not_clear_message_drafts() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let source = test_peer(1);
        let destination = test_peer(2);
        app.drafts.insert(source.id, "Черновик".into());
        app.drafts.insert(destination.id, "Другой черновик".into());
        app.forward_draft = Some(ForwardDraft {
            source,
            ids: vec![8, 9],
            query: String::new(),
            destination: Some(destination),
        });
        app.apply_event(Event::Forwarded {
            peer: destination.id,
            ids: vec![8, 9],
            confirmed: 2,
        });
        assert!(app.forward_draft.is_some());
        app.selected = Some(source);
        app.selecting = true;
        app.selected_messages.extend([8, 9]);
        app.apply_event(Event::Forwarded {
            peer: source.id,
            ids: vec![8, 9],
            confirmed: 1,
        });
        assert!(!app.selecting && app.selected_messages.is_empty());
        assert!(app.notice.as_ref().unwrap().contains("1 из 2"));
        assert!(app.forward_draft.is_none());
        assert_eq!(app.drafts[&source.id], "Черновик");
        assert_eq!(app.drafts[&destination.id], "Другой черновик");
    }

    #[test]
    fn read_receipt_only_advances_after_confirmation() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.read_in_flight = Some((peer.id, 9));
        app.apply_event(Event::ReadResult {
            peer: peer.id,
            max_id: 9,
            confirmed: false,
        });
        assert!(app.read.is_none() && app.read_in_flight.is_none());
        assert!(app.read_retry_after.is_some());
        app.read_in_flight = Some((peer.id, 9));
        app.apply_event(Event::ReadResult {
            peer: peer.id,
            max_id: 9,
            confirmed: true,
        });
        assert_eq!(app.read, Some((peer.id, 9)));
        assert!(app.read_retry_after.is_none());
    }

    #[test]
    fn chat_switch_waits_for_matching_history_and_preserves_old_chat_on_failure() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let old = test_peer(1);
        let next = test_peer(2);
        app.selected = Some(old);
        app.messages = vec![test_message(4)];
        app.drafts.insert(old.id, "Черновик".into());
        app.pending_chat = Some(ChatTarget {
            peer: next,
            external: None,
        });
        app.pending = 1;
        app.apply_event(Event::Error("Ошибка".into()));
        app.apply_event(Event::Done);
        assert!(app.pending_chat.is_none());
        assert_eq!(app.selected.unwrap().id, old.id);
        assert_eq!(app.messages[0].id, 4);
        app.pending_chat = Some(ChatTarget {
            peer: next,
            external: None,
        });
        app.apply_event(Event::History {
            peer: next.id,
            messages: vec![test_message(9)],
            older: false,
        });
        assert_eq!(app.selected.unwrap().id, next.id);
        assert_eq!(app.messages[0].id, 9);
        assert_eq!(app.drafts[&old.id], "Черновик");
    }

    #[test]
    fn global_navigation_only_changes_chat_after_matching_result() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let old = test_peer(1);
        let next = test_peer(2);
        app.selected = Some(old);
        app.global_search = true;
        app.pending_chat = Some(ChatTarget {
            peer: next,
            external: Some(("Новый чат".into(), true, 9)),
        });
        app.apply_event(Event::HistoryWindow {
            peer: next.id,
            direction: HistoryDirection::Around(8),
            messages: vec![test_message(8)],
            older: false,
            newer: false,
        });
        assert_eq!(app.selected.unwrap().id, old.id);
        assert!(app.global_search);
        app.apply_event(Event::HistoryWindow {
            peer: next.id,
            direction: HistoryDirection::Around(9),
            messages: vec![test_message(9)],
            older: false,
            newer: false,
        });
        assert_eq!(app.selected.unwrap().id, next.id);
        assert_eq!(app.scroll_target, Some(9));
        assert!(!app.global_search);
        assert!(app.external_writable);
    }

    #[test]
    fn confirmed_send_is_visible_immediately_without_duplicates() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        let other = test_peer(2);
        app.selected = Some(peer);
        app.history_verified = true;
        app.messages = vec![test_message(4)];
        app.drafts.insert(peer.id, "Текст".into());
        app.drafts.insert(other.id, "Другой текст".into());
        app.apply_event(Event::Sent {
            peer: peer.id,
            message: test_message(9),
        });
        assert_eq!(app.messages.len(), 2);
        assert_eq!(app.messages[1].id, 9);
        assert!(app.drafts[&peer.id].is_empty());
        assert_eq!(app.drafts[&other.id], "Другой текст");
        app.apply_event(Event::Sent {
            peer: peer.id,
            message: test_message(9),
        });
        assert_eq!(app.messages.len(), 2);
        app.historical = true;
        app.apply_event(Event::Sent {
            peer: peer.id,
            message: test_message(12),
        });
        assert_eq!(app.messages.len(), 2);
        assert!(app.notice.is_some());
    }

    #[test]
    fn reconnect_retains_visible_history_until_server_confirms_replacement() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.account_identity = Some(peer.id);
        app.selected = Some(peer);
        app.messages = vec![test_message(4)];
        app.history_verified = true;
        app.drafts.insert(peer.id, "Черновик".into());
        app.apply_event(Event::Disconnected);
        app.apply_event(Event::Stage(Stage::Ready));
        assert_eq!(app.messages[0].id, 4);
        assert!(!app.history_verified);
        assert!(app.reload_history);
        app.apply_event(Event::Error("Ошибка истории".into()));
        app.apply_event(Event::Done);
        assert_eq!(app.messages[0].id, 4);
        assert!(!app.history_verified);
        app.apply_event(Event::History {
            peer: peer.id,
            messages: vec![test_message(9)],
            older: false,
        });
        assert!(app.history_verified);
        assert_eq!(app.messages[0].id, 9);
        assert_eq!(app.drafts[&peer.id], "Черновик");
        app.apply_event(Event::LoggedOut);
        assert!(!app.history_verified);
        assert!(app.messages.is_empty());
    }

    #[test]
    fn leaving_code_or_password_screen_discards_login_secrets() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        app.code = Zeroizing::new("12345".into());
        app.password = Zeroizing::new("temporary".into());
        app.phone = Zeroizing::new("9991234567".into());
        app.apply_event(Event::Stage(Stage::Phone));
        assert!(app.code.is_empty() && app.password.is_empty());
        assert_eq!(app.phone.as_str(), "9991234567");
        app.code = Zeroizing::new("12345".into());
        app.password = Zeroizing::new("temporary".into());
        app.apply_event(Event::Disconnected);
        assert!(app.code.is_empty() && app.password.is_empty());
    }

    #[test]
    fn restoring_authorized_session_discards_deferred_login() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        app.pending = 1;
        app.login_after_connect = Some(Command::QrLogin);
        app.apply_event(Event::Stage(Stage::Ready));
        app.apply_event(Event::Done);
        assert!(app.login_after_connect.is_none());
        assert_eq!(app.pending, 0);
        app.login_after_connect = Some(Command::QrLogin);
        app.apply_event(Event::Disconnected);
        assert!(app.login_after_connect.is_none());
    }

    #[test]
    fn navigation_window_is_bounded_and_stays_separate_from_latest() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.messages = (101..=600).map(test_message).collect();
        app.apply_event(Event::History {
            peer: peer.id,
            messages: (1..=100).map(test_message).collect(),
            older: true,
        });
        assert_eq!(app.messages.len(), HISTORY_WINDOW);
        assert_eq!(app.messages.last().unwrap().id, 500);
        assert!(app.historical && app.newer_available);
        app.apply_event(Event::HistoryWindow {
            peer: peer.id,
            direction: HistoryDirection::Newer(500),
            messages: (501..=600).map(test_message).collect(),
            older: true,
            newer: false,
        });
        assert_eq!(app.messages.len(), HISTORY_WINDOW);
        assert_eq!(app.messages[0].id, 101);
        assert!(app.historical && !app.newer_available);
        app.apply_event(Event::HistoryWindow {
            peer: peer.id,
            direction: HistoryDirection::Around(17),
            messages: (1..=30).map(test_message).collect(),
            older: false,
            newer: true,
        });
        assert_eq!(app.scroll_target, Some(17));
        assert_eq!(app.messages[0].id, 1);
    }

    #[test]
    fn search_results_never_replace_history_or_cross_peers() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.messages = vec![test_message(4)];
        app.message_search = Some("найти".into());
        app.apply_event(Event::SearchResults {
            peer: test_peer(2).id,
            query: "найти".into(),
            messages: vec![test_message(1)],
        });
        assert!(app.search_results.is_none());
        app.apply_event(Event::SearchResults {
            peer: peer.id,
            query: "старый".into(),
            messages: vec![test_message(2)],
        });
        assert!(app.search_results.is_none());
        app.apply_event(Event::SearchResults {
            peer: peer.id,
            query: "найти".into(),
            messages: vec![test_message(3)],
        });
        assert_eq!(app.search_results.as_ref().unwrap().1[0].id, 3);
        assert_eq!(app.messages[0].id, 4);
        app.apply_event(Event::Changed);
        assert!(app.search_results.is_none());
    }

    #[test]
    fn stale_history_cannot_replace_selected_chat_and_pages_deduplicate() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.selected = Some(peer);
        app.messages = vec![test_message(2), test_message(3)];
        app.apply_event(Event::History {
            peer: test_peer(2).id,
            messages: vec![test_message(90)],
            older: false,
        });
        assert_eq!(app.messages[0].id, 2);
        app.apply_event(Event::History {
            peer: peer.id,
            messages: vec![test_message(1), test_message(2)],
            older: true,
        });
        assert_eq!(
            app.messages
                .iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn message_actions_are_scoped_to_peer_and_confirmed_by_server() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        let other = test_peer(2);
        app.selected = Some(peer);
        app.messages = vec![test_message(7), test_message(8)];
        app.drafts.insert(peer.id, "Черновик".into());
        app.reply_targets.insert(peer.id, 7);
        app.reply_targets.insert(other.id, 7);
        app.edits.insert(
            peer.id,
            EditDraft {
                id: 8,
                original: "До".into(),
                text: "После".into(),
            },
        );
        app.apply_event(Event::Error("Ошибка".into()));
        assert_eq!(app.edits[&peer.id].text, "После");
        app.apply_event(Event::Edited {
            peer: other.id,
            id: 8,
        });
        assert!(app.edits.contains_key(&peer.id));
        app.apply_event(Event::Edited {
            peer: peer.id,
            id: 8,
        });
        assert!(!app.edits.contains_key(&peer.id));
        assert_eq!(app.drafts[&peer.id], "Черновик");
        app.apply_event(Event::Deleted {
            peer: other.id,
            id: 7,
        });
        assert_eq!(app.messages.len(), 2);
        assert_eq!(app.reply_targets.get(&peer.id), Some(&7));
        app.apply_event(Event::Deleted {
            peer: peer.id,
            id: 7,
        });
        assert_eq!(app.messages[0].id, 8);
        assert!(app.reply_targets.is_empty());
    }

    #[test]
    fn password_error_keeps_password_screen_and_allows_resubmission() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        app.stage = Stage::Password;
        app.pending = 1;
        app.apply_event(Event::Error(
            "Не удалось обновить параметры проверки.".into(),
        ));
        app.apply_event(Event::Done);
        assert!(app.stage == Stage::Password);
        assert_eq!(app.pending, 0);
        assert!(app.error.is_some());
        assert!(app.submit(Command::Password(Zeroizing::new("test-only".into()))));
        assert_eq!(app.pending, 1);
    }

    #[test]
    fn cancelling_login_clears_qr_and_password_but_preserves_drafts() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        let peer = test_peer(1);
        app.drafts.insert(peer.id, "Сохранить".into());
        app.password = Zeroizing::new("temporary".into());
        app.pending = 1;
        app.apply_event(Event::QrCode {
            url: Zeroizing::new("tg://login?token=test".into()),
            expires: i32::MAX,
        });
        app.apply_event(Event::Stage(Stage::Qr));
        assert!(app.qr.is_some());
        app.apply_event(Event::LoginCancelled);
        assert!(app.qr.is_none() && app.password.is_empty());
        assert_eq!(app.pending, 0);
        assert!(app.stage == Stage::Setup);
        assert_eq!(app.drafts[&peer.id], "Сохранить");
    }

    #[test]
    fn phone_navigation_stays_visible_and_primary_label_is_centered() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        app.intro = false;
        app.focus_login = true;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1040.0, 720.0),
            )),
            ..Default::default()
        };
        for _ in 0..3 {
            let mut warmup = context.run_ui(input.clone(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.login(ui));
            });
            warmup.textures_delta.clear();
        }
        let mut output = context.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.login(ui));
        });
        output.textures_delta.clear();
        let find = |text: &str| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::epaint::Shape::Text(shape) if shape.galley.text() == text => {
                        let rect = egui::Rect::from_min_size(shape.pos, shape.galley.size());
                        assert!(
                            clipped.clip_rect.contains_rect(rect),
                            "{text} clipped: {:?}, rect {:?}",
                            clipped.clip_rect,
                            rect
                        );
                        Some(rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing text: {text}"))
        };
        let settings = find("НАСТРОЙКИ");
        assert!(settings.top() >= 0.0 && settings.bottom() < 64.0);
        assert!((find("Далее").center().x - 520.0).abs() < 2.0);
        assert!((find("Ваш номер телефона").left() - 370.0).abs() < 2.0);
        output.textures_delta.clear();
    }

    #[test]
    fn login_renders_without_network_or_credentials() {
        let context = egui::Context::default();
        let mut app = RustGram::empty(&context);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            context.set_theme(theme);
            for stage in [
                Stage::Setup,
                Stage::Phone,
                Stage::Code,
                Stage::Password,
                Stage::Qr,
            ] {
                app.stage = stage;
                app.intro = false;
                let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| app.login(ui));
                });
                assert!(!output.shapes.is_empty());
                output.textures_delta.clear();
            }
        }
        assert_eq!(app.pending, 0);
        assert!(app.backend.commands.capacity() > 0);
    }
}
