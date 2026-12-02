// SPDX-License-Identifier: GPL-3.0-only
use std::path::PathBuf;

use grammers_client::{media::Media, message::Message, peer::Peer, tl};
use grammers_session::types::{PeerId, PeerRef};
use zeroize::Zeroizing;

pub const PAGE_SIZE: usize = 100;
pub const MAX_SELECTION: usize = 100;
pub const UPLOAD_LIMIT: usize = 2000 * 1024 * 1024;
pub const DOWNLOAD_LIMIT: usize = 4000 * 1024 * 1024;

pub fn validate_caption(text: &str) -> Result<(), &'static str> {
    if text.encode_utf16().count() > 1024 {
        Err("Подпись к файлу должна содержать не более 1024 единиц UTF-16.")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    #[default]
    Setup,
    Phone,
    Code,
    Password,
    Qr,
    Ready,
}

pub struct Credentials {
    pub api_id: i32,
    pub api_hash: Zeroizing<String>,
}

impl Credentials {
    pub fn parse(id: &str, hash: &str) -> Result<Self, &'static str> {
        let api_id = id
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or("api_id должен быть положительным числом.")?;
        let hash = hash.trim();
        if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("api_hash должен содержать 32 шестнадцатеричных символа.");
        }
        Ok(Self {
            api_id,
            api_hash: Zeroizing::new(hash.to_owned()),
        })
    }
}

pub fn validate_phone(phone: &str) -> Result<(), &'static str> {
    let digits = phone
        .strip_prefix('+')
        .ok_or("Укажите номер с кодом страны, начиная с +.")?;
    if !(7..=15).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("После + нужно от 7 до 15 цифр без пробелов.");
    }
    Ok(())
}

pub fn validate_message(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("Введите сообщение.");
    }
    if text.encode_utf16().count() > 4096 {
        return Err("Сообщение слишком длинное: сократите его до 4096 единиц UTF-16.");
    }
    Ok(())
}

pub fn supported_peer(peer: &Peer) -> bool {
    matches!(peer, Peer::User(_) | Peer::Group(_) | Peer::Channel(_))
}

pub fn can_write(peer: &Peer) -> bool {
    match peer {
        Peer::Channel(channel) => {
            channel.raw.creator
                || channel
                    .admin_rights()
                    .is_some_and(|rights| rights.post_messages)
        }
        Peer::User(user) => !user.deleted(),
        Peer::Group(_) => true,
        Peer::Community(_) => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DialogCategory {
    Contact,
    User,
    Bot,
    Group,
    Channel,
}

pub struct Dialog {
    pub peer: PeerRef,
    pub title: String,
    pub preview: String,
    pub date: String,
    pub unread: i32,
    pub read_inbox_max_id: i32,
    pub pinned: bool,
    pub archived: bool,
    pub muted: bool,
    pub unread_mark: bool,
    pub can_write: bool,
    pub category: DialogCategory,
    pub self_chat: bool,
    pub mentions: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct FolderRules {
    pub contacts: bool,
    pub non_contacts: bool,
    pub groups: bool,
    pub broadcasts: bool,
    pub bots: bool,
    pub exclude_muted: bool,
    pub exclude_read: bool,
    pub exclude_archived: bool,
}

impl FolderRules {
    pub fn has_categories(self) -> bool {
        self.contacts || self.non_contacts || self.groups || self.broadcasts || self.bots
    }

    pub fn from_filter(filter: &tl::types::DialogFilter) -> Self {
        Self {
            contacts: filter.contacts,
            non_contacts: filter.non_contacts,
            groups: filter.groups,
            broadcasts: filter.broadcasts,
            bots: filter.bots,
            exclude_muted: filter.exclude_muted,
            exclude_read: filter.exclude_read,
            exclude_archived: filter.exclude_archived,
        }
    }

    pub fn apply(self, filter: &mut tl::types::DialogFilter) {
        filter.contacts = self.contacts;
        filter.non_contacts = self.non_contacts;
        filter.groups = self.groups;
        filter.broadcasts = self.broadcasts;
        filter.bots = self.bots;
        filter.exclude_muted = self.exclude_muted;
        filter.exclude_read = self.exclude_read;
        filter.exclude_archived = self.exclude_archived;
    }
}

pub struct ChatFolder {
    pub id: i32,
    pub title: String,
    pub members: Vec<PeerId>,
    pub rules: Option<FolderRules>,
}

#[derive(Clone)]
pub struct FolderEdit {
    pub id: i32,
    pub expected: Option<(String, FolderRules)>,
    pub title: String,
    pub rules: FolderRules,
    pub included: Vec<PeerRef>,
}

pub fn validate_folder_title(title: &str) -> Result<(), &'static str> {
    if title.trim().is_empty()
        || title.encode_utf16().count() > 12
        || title.chars().any(char::is_control)
    {
        Err("Название папки: от 1 до 12 единиц UTF-16 без управляющих символов.")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum DialogAction {
    Archive(bool),
    Pin(bool),
    Mute(bool),
    Unread,
    Read,
}

pub const HISTORY_WINDOW: usize = 500;

pub struct GlobalHit {
    pub peer: PeerRef,
    pub title: String,
    pub message: ChatMessage,
    pub can_write: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryDirection {
    Around(i32),
    Newer(i32),
}

pub struct ChatMessage {
    pub id: i32,
    pub date: String,
    pub sender: String,
    pub text: String,
    pub outgoing: bool,
    pub reply_to: Option<i32>,
    pub edited: bool,
    pub can_reply: bool,
    pub can_edit: bool,
    pub can_delete: bool,
    pub can_download: bool,
    pub can_preview: bool,
    pub can_forward: bool,
    pub forwarded: bool,
    pub pinned: bool,
    pub reactions: Vec<ReactionSummary>,
}

pub struct ReactionSummary {
    pub label: String,
    pub count: i32,
    pub chosen: bool,
}

pub const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "🔥", "🥰", "👏", "😁", "😢"];

pub fn can_forward(message: &Message) -> bool {
    let tl::enums::Message::Message(raw) = &message.raw else {
        return false;
    };
    if raw.noforwards || raw.ttl_period.is_some() {
        return false;
    }
    match message.media() {
        Some(Media::Photo(photo)) => photo.ttl_seconds().is_none(),
        Some(Media::Document(document)) => document.raw.ttl_seconds.is_none(),
        _ => can_reply(message),
    }
}

fn reaction_summary(message: &Message) -> Vec<ReactionSummary> {
    let tl::enums::Message::Message(raw) = &message.raw else {
        return Vec::new();
    };
    let Some(tl::enums::MessageReactions::Reactions(reactions)) = &raw.reactions else {
        return Vec::new();
    };
    reactions
        .results
        .iter()
        .filter_map(|entry| {
            let tl::enums::ReactionCount::Count(entry) = entry;
            let label = match &entry.reaction {
                tl::enums::Reaction::Emoji(emoji) => emoji.emoticon.clone(),
                tl::enums::Reaction::CustomEmoji(_) => "Эмодзи".into(),
                tl::enums::Reaction::Paid => "⭐".into(),
                _ => return None,
            };
            Some(ReactionSummary {
                label,
                count: entry.count,
                chosen: entry.chosen_order.is_some(),
            })
        })
        .collect()
}

pub fn downloadable_media(message: &Message) -> Option<Media> {
    let tl::enums::Message::Message(raw) = &message.raw else {
        return None;
    };
    if raw.noforwards || raw.ttl_period.is_some() {
        return None;
    }
    let media = message.media()?;
    let allowed = match &media {
        Media::Photo(photo) => photo.ttl_seconds().is_none(),
        Media::Document(document) => document.raw.ttl_seconds.is_none(),
        _ => false,
    };
    if allowed && media.size().is_none_or(|size| size <= DOWNLOAD_LIMIT) {
        Some(media)
    } else {
        None
    }
}

pub fn can_edit_text(message: &Message) -> bool {
    message.outgoing()
        && !message.text().is_empty()
        && message.media().is_none()
        && message.rich_message().is_none()
        && message.fmt_entities().is_none_or(Vec::is_empty)
        && message.forward_header().is_none()
        && message.via_bot_id().is_none()
        && message.reply_markup().is_none()
}

pub fn can_reply(message: &Message) -> bool {
    message.action().is_none()
        && (!message.text().is_empty()
            || message.media().is_some()
            || message.rich_message().is_some())
}

impl From<&Message> for ChatMessage {
    fn from(message: &Message) -> Self {
        let mut text = message.text().to_owned();
        if let Some(media) = message.media() {
            if !text.is_empty() {
                text.push('\n');
            }
            match &media {
                Media::Photo(_) => text.push_str("[Фото]"),
                Media::Document(document) => {
                    let name = document.name().unwrap_or("Файл");
                    let name: String = name.chars().filter(|ch| !ch.is_control()).collect();
                    text.push_str(&format!("[Файл: {name}]"));
                }
                Media::Sticker(_) => text.push_str("[Стикер]"),
                Media::Poll(_) => text.push_str("[Опрос]"),
                Media::Contact(_) => text.push_str("[Контакт]"),
                _ => text.push_str("[Медиа: просмотр пока недоступен]"),
            }
        }
        if text.is_empty() {
            text.push_str("[Служебное сообщение]");
        }
        Self {
            id: message.id(),
            date: message.date().to_string(),
            sender: message
                .sender()
                .and_then(Peer::name)
                .unwrap_or("Неизвестный отправитель")
                .to_owned(),
            text,
            outgoing: message.outgoing(),
            reply_to: message.reply_to_message_id(),
            edited: message.edit_date().is_some(),
            can_reply: can_reply(message),
            can_edit: can_edit_text(message),
            can_delete: message.outgoing() && can_reply(message),
            can_download: downloadable_media(message).is_some(),
            can_preview: matches!(downloadable_media(message), Some(Media::Photo(_))),
            can_forward: can_forward(message),
            forwarded: message.forward_header().is_some(),
            pinned: message.pinned(),
            reactions: reaction_summary(message),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BrowseKind {
    Pinned,
    PhotoVideo,
    Documents,
    Voice,
    Music,
    Gif,
}

impl BrowseKind {
    pub const ALL: [Self; 6] = [
        Self::Pinned,
        Self::PhotoVideo,
        Self::Documents,
        Self::Voice,
        Self::Music,
        Self::Gif,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "Закреплённые",
            Self::PhotoVideo => "Фото и видео",
            Self::Documents => "Файлы",
            Self::Voice => "Голосовые",
            Self::Music => "Музыка",
            Self::Gif => "GIF",
        }
    }

    pub fn filter(self) -> tl::enums::MessagesFilter {
        use tl::types::*;
        match self {
            Self::Pinned => InputMessagesFilterPinned {}.into(),
            Self::PhotoVideo => InputMessagesFilterPhotoVideo {}.into(),
            Self::Documents => InputMessagesFilterDocument {}.into(),
            Self::Voice => InputMessagesFilterVoice {}.into(),
            Self::Music => InputMessagesFilterMusic {}.into(),
            Self::Gif => InputMessagesFilterGif {}.into(),
        }
    }
}

pub struct DeviceSession {
    pub hash: i64,
    pub current: bool,
    pub unconfirmed: bool,
    pub name: String,
    pub app: String,
    pub system: String,
    pub location: String,
    pub last_active: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeviceAction {
    Confirm,
    Revoke,
}

pub enum Command {
    Connect(Credentials),
    Resume(Credentials, PeerId),
    Phone(Zeroizing<String>),
    Code(Zeroizing<String>),
    Password(Zeroizing<String>),
    QrLogin,
    UsePhone,
    CancelLogin,
    RefreshDialogs,
    LoadDevices,
    ManageDevice {
        hash: i64,
        action: DeviceAction,
    },
    Reconnect,
    History {
        peer: PeerRef,
        before: Option<i32>,
    },
    Navigate {
        peer: PeerRef,
        direction: HistoryDirection,
    },
    GlobalSearch {
        query: String,
    },
    ManageDialog {
        peer: PeerRef,
        action: DialogAction,
    },
    MoreDialogs,
    SaveFolder(FolderEdit),
    Read {
        peer: PeerRef,
        max_id: i32,
    },
    Search {
        peer: PeerRef,
        query: String,
    },
    Browse {
        peer: PeerRef,
        kind: BrowseKind,
        before: Option<i32>,
    },
    Typing(PeerRef),
    Send {
        peer: PeerRef,
        text: String,
        reply_to: Option<i32>,
    },
    SendFile {
        peer: PeerRef,
        path: PathBuf,
        caption: String,
        photo: bool,
        reply_to: Option<i32>,
        cancel: tokio::sync::oneshot::Receiver<()>,
    },
    PreviewPhoto {
        peer: PeerRef,
        id: i32,
        cancel: tokio::sync::oneshot::Receiver<()>,
    },
    Download {
        peer: PeerRef,
        id: i32,
        cancel: tokio::sync::oneshot::Receiver<()>,
    },
    Forward {
        peer: PeerRef,
        ids: Vec<i32>,
        destination: PeerRef,
    },
    React {
        peer: PeerRef,
        id: i32,
        emoji: Option<&'static str>,
    },
    PinMessage {
        peer: PeerRef,
        id: i32,
        pinned: bool,
    },
    Edit {
        peer: PeerRef,
        id: i32,
        original: String,
        text: String,
    },
    Delete {
        peer: PeerRef,
        id: i32,
    },
    Logout,
}

pub enum Event {
    Stage(Stage),
    AccountIdentity(PeerId),
    SessionExpired,
    ConnectionChecked {
        mode: &'static str,
        elapsed_ms: u128,
    },
    QrCode {
        url: Zeroizing<String>,
        expires: i32,
    },
    Dialogs(Vec<Dialog>),
    Devices {
        sessions: Vec<DeviceSession>,
        ttl_days: i32,
    },
    DevicesChanged,
    DeviceManaged {
        hash: i64,
        action: DeviceAction,
    },
    Folders(Vec<ChatFolder>),
    FolderSaved {
        id: i32,
    },
    DialogManaged {
        peer: PeerId,
        action: DialogAction,
    },
    DialogsChanged,
    History {
        peer: PeerId,
        messages: Vec<ChatMessage>,
        older: bool,
    },
    HistoryWindow {
        peer: PeerId,
        direction: HistoryDirection,
        messages: Vec<ChatMessage>,
        older: bool,
        newer: bool,
    },
    GlobalResults {
        query: String,
        hits: Vec<GlobalHit>,
    },
    BrowseResults {
        peer: PeerId,
        kind: BrowseKind,
        before: Option<i32>,
        messages: Vec<ChatMessage>,
    },
    IncomingAttention(PeerId),
    SearchResults {
        peer: PeerId,
        query: String,
        messages: Vec<ChatMessage>,
    },
    Sent {
        peer: PeerId,
        message: ChatMessage,
    },
    TransferProgress {
        bytes: usize,
        total: Option<usize>,
    },
    UploadProgress {
        bytes: usize,
        total: usize,
    },
    UploadCommitting,
    Downloaded {
        path: PathBuf,
    },
    DownloadCancelled,
    PhotoPreview {
        peer: PeerId,
        id: i32,
        image: eframe::egui::ColorImage,
    },
    Edited {
        peer: PeerId,
        id: i32,
    },
    Deleted {
        peer: PeerId,
        id: i32,
    },
    Forwarded {
        peer: PeerId,
        ids: Vec<i32>,
        confirmed: usize,
    },
    MessageUpdated {
        peer: PeerId,
        message: ChatMessage,
        edited: bool,
    },
    RemoteDeleted {
        channel_id: Option<i64>,
        ids: Vec<i32>,
    },
    ReadResult {
        peer: PeerId,
        max_id: i32,
        confirmed: bool,
    },
    Changed,
    Error(String),
    Done,
    LoggedOut,
    Disconnected,
    Reconnect,
    LoginCancelled,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_reject_invalid_values() {
        for id in ["", "0", "-1", "2147483648", "abc"] {
            assert!(Credentials::parse(id, &"a".repeat(32)).is_err());
        }
        for hash in ["".to_owned(), "f".repeat(31), "g".repeat(32)] {
            assert!(Credentials::parse("123", &hash).is_err());
        }
        assert!(Credentials::parse(" 123 ", &"A".repeat(32)).is_ok());
    }

    #[test]
    fn phone_is_international_ascii_digits() {
        assert!(validate_phone("+79991234567").is_ok());
        for phone in [
            "79991234567",
            "+123",
            "+7 9991234567",
            "+１２３４５６７",
            "+1234567890123456",
        ] {
            assert!(validate_phone(phone).is_err(), "{phone}");
        }
    }

    #[test]
    fn captions_allow_empty_but_enforce_utf16_limit() {
        assert!(validate_caption("").is_ok());
        assert!(validate_caption(&"😀".repeat(512)).is_ok());
        assert!(validate_caption(&"😀".repeat(513)).is_err());
    }

    #[test]
    fn message_limit_handles_unicode_and_empty_text() {
        assert!(validate_message(" \n\t").is_err());
        assert!(validate_message(&"я".repeat(4096)).is_ok());
        assert!(validate_message(&"я".repeat(4097)).is_err());
        assert!(validate_message(&"😀".repeat(2048)).is_ok());
        assert!(validate_message(&"😀".repeat(2049)).is_err());
    }
}
