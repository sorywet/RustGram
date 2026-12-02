// SPDX-License-Identifier: GPL-3.0-only
mod chats;
mod devices;
mod media;
mod proxy;

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use eframe::egui;
use grammers_client::{
    Client,
    message::{InputMessage, InputReactions, Message},
    update::Update,
};
use grammers_mtsender::{ConnectionParams, NoRetries, SenderPool, UpdatesConfiguration};
use grammers_session::{
    storages::{MemorySession, SqliteSession},
    types::{PeerId, PeerRef},
};
use tokio::sync::mpsc;

use crate::{auth, model::*, storage::Storage};

pub struct Backend {
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

pub struct Emitter {
    sender: mpsc::Sender<Event>,
    context: egui::Context,
}

impl Emitter {
    pub async fn emit(&self, event: Event) -> Result<()> {
        self.sender.send(event).await.context("Интерфейс закрыт.")?;
        self.context.request_repaint();
        Ok(())
    }

    pub async fn error(&self, error: anyhow::Error) -> Result<()> {
        self.emit(Event::Error(error.to_string())).await
    }
}

pub async fn request<T, E>(future: impl Future<Output = Result<T, E>>) -> Result<T>
where
    E: Into<anyhow::Error>,
{
    tokio::time::timeout(Duration::from_secs(30), future)
        .await
        .context("Telegram не ответил за 30 секунд. Проверьте соединение.")?
        .map_err(Into::into)
}

pub type ProxyProbeReceiver = tokio::sync::oneshot::Receiver<Result<u128, String>>;

async fn probe_transport(config: crate::settings::ProxyConfig, api_id: i32) -> Result<u128> {
    let started = std::time::Instant::now();
    let transport = proxy::TransportProxy::prepare(Some(config)).await?;
    let SenderPool {
        runner,
        handle,
        updates: _updates,
    } = SenderPool::with_configuration(
        Arc::new(MemorySession::default()),
        api_id,
        ConnectionParams {
            retry_policy: Box::new(NoRetries),
            proxy_url: transport.url(),
            ..Default::default()
        },
    );
    let client = Client::new(handle.clone());
    let mut task = tokio::spawn(runner.run());
    let result = request(client.is_authorized())
        .await
        .map(|_| started.elapsed().as_millis());
    handle.quit();
    if tokio::time::timeout(Duration::from_secs(2), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
    result
}

impl Backend {
    pub fn probe_proxy(
        config: crate::settings::ProxyConfig,
        api_id: i32,
        context: egui::Context,
    ) -> ProxyProbeReceiver {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(probe_transport(config, api_id))
            }))
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| {
                "Нет ответа Telegram через этот прокси. Проверьте адрес, порт и авторизацию."
                    .to_owned()
            });
            let _ = sender.send(result);
            context.request_repaint();
        });
        receiver
    }

    pub fn spawn(context: egui::Context) -> Self {
        let (sender, commands) = mpsc::channel(16);
        let (events, receiver) = mpsc::channel(32);
        std::thread::spawn(move || {
            let emitter = Emitter {
                sender: events,
                context,
            };
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => {
                    // shortcut: grammers panics on some unsupported login responses; remove this guard after upstream handles them.
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        runtime.block_on(run(commands, &emitter))
                    }))
                    .is_err()
                    {
                        let _ = emitter.sender.blocking_send(Event::Error("Сетевая библиотека остановилась. Этот вариант входа может не поддерживаться; используйте официальный клиент.".into()));
                        emitter.context.request_repaint();
                    }
                }
                Err(_) => {
                    let _ = emitter.sender.blocking_send(Event::Error(
                        "Не удалось запустить сетевой поток. Перезапустите RustGram.".into(),
                    ));
                    emitter.context.request_repaint();
                }
            }
        });
        Self {
            commands: sender,
            events: receiver,
        }
    }
}

async fn run(mut commands: mpsc::Receiver<Command>, events: &Emitter) {
    while let Some(command) = commands.recv().await {
        let (credentials, expected_account) = match command {
            Command::Connect(credentials) => (credentials, None),
            Command::Resume(credentials, peer) => (credentials, Some(peer)),
            _ => continue,
        };
        let event = match account(credentials, expected_account, &mut commands, events).await {
            Ok(AccountEnd::SignedOut) => Event::LoggedOut,
            Ok(AccountEnd::Cancelled) => Event::LoginCancelled,
            Ok(AccountEnd::Expired) => Event::SessionExpired,
            Ok(AccountEnd::Reconnect) => Event::Reconnect,
            Ok(AccountEnd::Closed) => break,
            Err(error) => {
                if events.error(error).await.is_err() {
                    break;
                }
                Event::Disconnected
            }
        };
        if events.emit(event).await.is_err() {
            break;
        }
    }
}

enum AccountEnd {
    SignedOut,
    Cancelled,
    Expired,
    Reconnect,
    Closed,
}

async fn account(
    credentials: Credentials,
    expected_account: Option<PeerId>,
    commands: &mut mpsc::Receiver<Command>,
    events: &Emitter,
) -> Result<AccountEnd> {
    let storage = Storage::open()?;
    let session = Arc::new(SqliteSession::open(&storage.session_path).await?);
    let transport = proxy::TransportProxy::prepare(crate::settings::effective_proxy()?).await?;
    let SenderPool {
        runner,
        handle,
        mut updates,
    } = SenderPool::with_configuration(
        Arc::clone(&session),
        credentials.api_id,
        ConnectionParams {
            app_version: format!("RustGram {}", env!("CARGO_PKG_VERSION")),
            retry_policy: Box::new(NoRetries),
            proxy_url: transport.url(),
            ..Default::default()
        },
    );
    let client = Client::new(handle.clone());
    let mut task = tokio::spawn(runner.run());
    let result = async {
        let started = std::time::Instant::now();
        let authorized = request(client.is_authorized())
            .await
            .context("Не удалось установить MTProto-соединение с Telegram.")?;
        events.emit(Event::ConnectionChecked {
            mode: transport.label(),
            elapsed_ms: started.elapsed().as_millis(),
        }).await?;
        let mut buffered = VecDeque::new();
        if !authorized && expected_account.is_some() {
            return Ok(AccountEnd::Expired);
        }
        if !authorized {
        match auth::authenticate(&client, &credentials, &session, &mut updates, &mut buffered, commands, events).await? {
            auth::Outcome::Authorized => {},
            auth::Outcome::Cancelled => return Ok(AccountEnd::Cancelled),
            auth::Outcome::Reconnect => return Ok(AccountEnd::Reconnect),
            auth::Outcome::Closed => return Ok(AccountEnd::Closed),
        }
        }
        drop(credentials);
        let identity = request(client.get_me()).await?.id();
        if expected_account.is_some_and(|expected| identity != expected) {
            return Ok(AccountEnd::Expired);
        }
        events.emit(Event::AccountIdentity(identity)).await?;
        events.emit(Event::Stage(Stage::Ready)).await?;
        let mut peers = HashMap::new();
        let mut dialog_limit = PAGE_SIZE;
        if let Err(error) = refresh_dialogs(&client, &mut peers, dialog_limit, events).await {
            events.error(error).await?;
        }
        events.emit(Event::Done).await?;
        let (forward, receiver) = mpsc::channel(100);
        tokio::spawn(async move {
            while let Some(packet) = buffered.pop_front() {
                if forward.send(packet).await.is_err() { return; }
            }
            while let Some(packet) = updates.recv().await {
                if forward.send(packet).await.is_err() { return; }
            }
        });
        let mut stream = request(async {
            client.stream_updates(receiver, UpdatesConfiguration { catch_up: true }).await.map_err(anyhow::Error::from_boxed)
        }).await?;
        let mut newest: Option<Message> = None;
        let mut signed_out = false;
        let mut reconnect = false;
        let mut heartbeat = tokio::time::interval(Duration::from_secs(60));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        heartbeat.tick().await;
        loop {
            tokio::select! {
                _ = heartbeat.tick() => {
                    if !request(client.is_authorized()).await? {
                        return Ok(AccountEnd::Expired);
                    }
                }
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    if matches!(command, Command::Reconnect) {
                        reconnect = true;
                        break;
                    }
                    let background = matches!(command, Command::Typing(_) | Command::Read { .. });
                    if matches!(command, Command::Logout) {
                        match request(client.sign_out()).await {
                            Ok(_) => { signed_out = true; break; }
                            Err(error) => events.error(error).await?,
                        }
                    } else if let Command::Read { peer, max_id } = command {
                        let confirmed = match newest.as_ref().filter(|message| {
                            message.peer_id() == peer.id && message.id() == max_id
                        }) {
                            Some(message) => match request(message.mark_as_read()).await {
                                Ok(()) => true,
                                Err(error) => {
                                    events.error(error).await?;
                                    false
                                }
                            },
                            None => false,
                        };
                        events.emit(Event::ReadResult { peer: peer.id, max_id, confirmed }).await?;
                        if confirmed {
                            events.emit(Event::DialogsChanged).await?;
                        }
                    } else if let Err(error) = execute(&client, command, &mut peers, &mut newest, &mut dialog_limit, events).await {
                        if !background { events.error(error).await?; }
                    }
                    if !background { events.emit(Event::Done).await?; }
                }
                update = stream.next() => {
                    match update? {
                        Update::NewMessage(message) => {
                            let peer = message.peer_id();
                            if let Some(reference) = message.peer_ref().await.map_err(anyhow::Error::from_boxed)? {
                                peers.insert(peer, reference);
                            }
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default().as_secs() as i64;
                            let age = now.saturating_sub(message.date().as_second());
                            if !message.outgoing() && (0..=30).contains(&age) {
                                events.emit(Event::IncomingAttention(peer)).await?;
                            }
                            events.emit(Event::MessageUpdated {
                                peer,
                                message: ChatMessage::from(&*message),
                                edited: false,
                            }).await?;
                        }
                        Update::MessageEdited(message) => {
                            events.emit(Event::MessageUpdated {
                                peer: message.peer_id(),
                                message: ChatMessage::from(&*message),
                                edited: true,
                            }).await?;
                        }
                        Update::MessageDeleted(deletion) => {
                            events.emit(Event::RemoteDeleted {
                                channel_id: deletion.channel_id(),
                                ids: deletion.into_messages(),
                            }).await?;
                        }
                        Update::Raw(raw) if matches!(&raw.raw,
                            grammers_client::tl::enums::Update::MessageReactions(_)
                            | grammers_client::tl::enums::Update::PinnedMessages(_)
                            | grammers_client::tl::enums::Update::PinnedChannelMessages(_)) => {
                            events.emit(Event::Changed).await?;
                        }
                        Update::Raw(raw) if matches!(&raw.raw, grammers_client::tl::enums::Update::NewAuthorization(_)) => {
                            events.emit(Event::DevicesChanged).await?;
                        }
                        Update::Raw(raw) if chats::affects_dialogs(&raw.raw) => {
                            events.emit(Event::DialogsChanged).await?;
                        }
                        _ => {}
                    }
                }
            }
        }
        if !signed_out {
            request(async { stream.sync_update_state().await.map_err(anyhow::Error::from_boxed) }).await?;
        }
        Ok(if signed_out {
            AccountEnd::SignedOut
        } else if reconnect {
            AccountEnd::Reconnect
        } else {
            AccountEnd::Closed
        })
    }.await;
    handle.quit();
    // A TCP connect inside grammers can outlive the request timeout.
    if tokio::time::timeout(Duration::from_secs(2), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
    drop(client);
    drop(handle);
    drop(transport);
    drop(session);
    if matches!(result, Ok(AccountEnd::SignedOut))
        && let Err(error) = storage.remove_session()
    {
        // Telegram has already revoked this authorization. Clear the UI account
        // even when a local filesystem error prevents removing the old file.
        events.error(error).await?;
    }
    result
}

async fn dialogs(
    client: &Client,
    peers: &mut HashMap<PeerId, PeerRef>,
    limit: usize,
) -> Result<Vec<Dialog>> {
    request(async {
        let mut iterator = client.iter_dialogs().limit(limit);
        let mut dialogs = Vec::new();
        while let Some(dialog) = iterator.next().await? {
            if !supported_peer(dialog.peer()) {
                continue;
            }
            let grammers_client::tl::enums::Dialog::Dialog(raw) = &dialog.raw else {
                continue;
            };
            let grammers_client::tl::enums::PeerNotifySettings::Settings(notify) =
                &raw.notify_settings;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let muted = notify.mute_until.is_some_and(|until| i64::from(until) > now as i64);
            let category = match dialog.peer() {
                grammers_client::peer::Peer::User(user) if user.is_bot() => DialogCategory::Bot,
                grammers_client::peer::Peer::User(user) if user.contact() => DialogCategory::Contact,
                grammers_client::peer::Peer::User(_) => DialogCategory::User,
                grammers_client::peer::Peer::Channel(_) => DialogCategory::Channel,
                _ => DialogCategory::Group,
            };
            let (preview, date) = dialog.last_message.as_ref().map_or_else(
                || (String::new(), String::new()),
                |message| {
                    let message = ChatMessage::from(message);
                    let prefix = if message.outgoing { "Вы: " } else { "" };
                    let preview = message
                        .text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    (format!("{prefix}{preview}"), message.date)
                },
            );
            dialogs.push(Dialog {
                peer: dialog.peer_ref(),
                title: dialog.peer().name().unwrap_or("Без имени").to_owned(),
                preview,
                date,
                unread: raw.unread_count,
                read_inbox_max_id: raw.read_inbox_max_id,
                pinned: raw.pinned,
                archived: raw.folder_id == Some(1),
                muted,
                unread_mark: raw.unread_mark,
                can_write: can_write(dialog.peer()),
                category,
                self_chat: matches!(dialog.peer(), grammers_client::peer::Peer::User(user) if user.is_self()),
                mentions: raw.unread_mentions_count,
            });
        }
        Ok::<_, grammers_client::InvocationError>(dialogs)
    })
    .await
    .inspect(|dialogs| {
        // Keep references discovered through global search until the account closes.
        peers.extend(dialogs.iter().map(|dialog| (dialog.peer.id, dialog.peer)));
    })
}

async fn refresh_dialogs(
    client: &Client,
    peers: &mut HashMap<PeerId, PeerRef>,
    limit: usize,
    events: &Emitter,
) -> Result<()> {
    let list = dialogs(client, peers, limit).await?;
    let folders = chats::folders(client, &list).await;
    events.emit(Event::Dialogs(list)).await?;
    match folders {
        Ok(folders) => events.emit(Event::Folders(folders)).await?,
        Err(error) => events.error(error).await?,
    }
    Ok(())
}

async fn history(client: &Client, peer: PeerRef, before: Option<i32>) -> Result<Vec<Message>> {
    request(async {
        let mut iterator = client.iter_messages(peer).limit(PAGE_SIZE);
        if let Some(before) = before {
            iterator = iterator.offset_id(before);
        }
        let mut messages = Vec::new();
        while let Some(message) = iterator.next().await? {
            if message.peer_id() == peer.id && before.is_none_or(|id| message.id() < id) {
                messages.push(message);
            }
        }
        messages.reverse();
        Ok::<_, grammers_client::InvocationError>(messages)
    })
    .await
}

async fn newer_history(client: &Client, peer: PeerRef, after: i32) -> Result<Vec<Message>> {
    request(async {
        let mut iterator = client
            .iter_messages(peer)
            .offset_id(after)
            .reverse(true)
            .limit(PAGE_SIZE);
        let mut messages = Vec::new();
        while let Some(message) = iterator.next().await? {
            if message.id() > after && message.peer_id() == peer.id {
                messages.push(message);
            }
        }
        Ok::<_, grammers_client::InvocationError>(messages)
    })
    .await
}

async fn message_in_peer(client: &Client, peer: PeerRef, id: i32) -> Result<Message> {
    let messages = request(client.get_messages_by_id(peer, &[id])).await?;
    messages
        .into_iter()
        .flatten()
        .find(|message| message.peer_id() == peer.id && message.id() == id)
        .context("Сообщение больше недоступно в этом чате.")
}

async fn refresh_message(client: &Client, peer: PeerRef, id: i32, events: &Emitter) -> Result<()> {
    match message_in_peer(client, peer, id).await {
        Ok(message) => {
            events
                .emit(Event::MessageUpdated {
                    peer: peer.id,
                    message: ChatMessage::from(&message),
                    edited: true,
                })
                .await
        }
        Err(_) => {
            events.emit(Event::Changed).await?;
            events
                .emit(Event::Error(
                    "Действие подтверждено, но не удалось обновить сообщение. Обновите историю."
                        .into(),
                ))
                .await
        }
    }
}

async fn execute(
    client: &Client,
    command: Command,
    peers: &mut HashMap<PeerId, PeerRef>,
    newest: &mut Option<Message>,
    dialog_limit: &mut usize,
    events: &Emitter,
) -> Result<()> {
    if matches!(command, Command::LoadDevices) {
        return devices::refresh(client, events).await;
    }
    if let Command::ManageDevice { hash, action } = command {
        devices::manage(client, hash, action).await?;
        events.emit(Event::DeviceManaged { hash, action }).await?;
        return devices::refresh(client, events).await;
    }
    if let Command::SaveFolder(mut edit) = command {
        for included in &mut edit.included {
            *included = *peers
                .get(&included.id)
                .context("Один из чатов папки недоступен.")?;
        }
        chats::save_folder(client, &edit).await?;
        events.emit(Event::FolderSaved { id: edit.id }).await?;
        return events.emit(Event::DialogsChanged).await;
    }
    if matches!(command, Command::RefreshDialogs | Command::MoreDialogs) {
        if matches!(command, Command::MoreDialogs) {
            *dialog_limit = dialog_limit.saturating_add(PAGE_SIZE);
        }
        return refresh_dialogs(client, peers, *dialog_limit, events).await;
    }
    if let Command::GlobalSearch { query } = command {
        if query.trim().is_empty() || query.len() > 1024 {
            bail!("Введите запрос длиной до 1024 байт.");
        }
        let hits = request(async {
            let mut iterator = client.search_all_messages().query(&query).limit(PAGE_SIZE);
            let mut hits = Vec::new();
            while let Some(message) = iterator.next().await? {
                let Some(peer) = message
                    .peer_ref()
                    .await
                    .map_err(anyhow::Error::from_boxed)?
                else {
                    continue;
                };
                if peer.id != message.peer_id() {
                    continue;
                }
                let title = message
                    .peer()
                    .and_then(|peer| peer.name())
                    .unwrap_or("Диалог")
                    .to_owned();
                hits.push(GlobalHit {
                    peer,
                    title,
                    message: ChatMessage::from(&message),
                    can_write: message.peer().is_some_and(can_write),
                });
            }
            Ok::<_, anyhow::Error>(hits)
        })
        .await?;
        peers.extend(hits.iter().map(|hit| (hit.peer.id, hit.peer)));
        return events.emit(Event::GlobalResults { query, hits }).await;
    }
    let peer = match &command {
        Command::History { peer, .. }
        | Command::Navigate { peer, .. }
        | Command::ManageDialog { peer, .. }
        | Command::Send { peer, .. }
        | Command::SendFile { peer, .. }
        | Command::Download { peer, .. }
        | Command::PreviewPhoto { peer, .. }
        | Command::Forward { peer, .. }
        | Command::React { peer, .. }
        | Command::PinMessage { peer, .. }
        | Command::Edit { peer, .. }
        | Command::Delete { peer, .. }
        | Command::Search { peer, .. }
        | Command::Browse { peer, .. }
        | Command::Typing(peer) => *peers
            .get(&peer.id)
            .context("Диалог недоступен. Обновите список диалогов.")?,
        _ => bail!("Команда недоступна после входа."),
    };
    match command {
        Command::History { before, .. } => {
            let messages = history(client, peer, before).await?;
            if before.is_none() {
                *newest = messages.last().cloned();
            }
            events
                .emit(Event::History {
                    peer: peer.id,
                    messages: messages.iter().map(ChatMessage::from).collect(),
                    older: before.is_some(),
                })
                .await?;
        }
        Command::Navigate { direction, .. } => {
            let (messages, older, newer) = match direction {
                HistoryDirection::Around(id) => {
                    let target = message_in_peer(client, peer, id).await?;
                    let mut before = history(client, peer, Some(id)).await?;
                    let after = newer_history(client, peer, id).await?;
                    let older = before.len() == PAGE_SIZE;
                    let newer = after.len() == PAGE_SIZE;
                    before.push(target);
                    before.extend(after);
                    (before, older, newer)
                }
                HistoryDirection::Newer(id) => {
                    let after = newer_history(client, peer, id).await?;
                    let newer = after.len() == PAGE_SIZE;
                    (after, true, newer)
                }
            };
            events
                .emit(Event::HistoryWindow {
                    peer: peer.id,
                    direction,
                    messages: messages.iter().map(ChatMessage::from).collect(),
                    older,
                    newer,
                })
                .await?;
        }
        Command::ManageDialog { action, .. } => {
            chats::manage(client, peer, action).await?;
            events
                .emit(Event::DialogManaged {
                    peer: peer.id,
                    action,
                })
                .await?;
            events.emit(Event::DialogsChanged).await?;
        }
        Command::Browse { kind, before, .. } => {
            let messages = request(async {
                let mut iterator = client
                    .search_messages(peer)
                    .filter(kind.filter())
                    .limit(PAGE_SIZE);
                if let Some(before) = before {
                    iterator = iterator.offset_id(before);
                }
                let mut messages = Vec::new();
                while let Some(message) = iterator.next().await? {
                    if message.peer_id() == peer.id && before.is_none_or(|id| message.id() < id) {
                        messages.push(ChatMessage::from(&message));
                    }
                }
                Ok::<_, grammers_client::InvocationError>(messages)
            })
            .await?;
            events
                .emit(Event::BrowseResults {
                    peer: peer.id,
                    kind,
                    before,
                    messages,
                })
                .await?;
        }
        Command::Search { query, .. } => {
            if query.trim().is_empty() || query.len() > 1024 {
                bail!("Введите запрос длиной до 1024 байт.");
            }
            let messages = request(async {
                let mut iterator = client.search_messages(peer).query(&query).limit(PAGE_SIZE);
                let mut messages = Vec::new();
                while let Some(message) = iterator.next().await? {
                    if message.peer_id() == peer.id {
                        messages.push(ChatMessage::from(&message));
                    }
                }
                Ok::<_, grammers_client::InvocationError>(messages)
            })
            .await?;
            events
                .emit(Event::SearchResults {
                    peer: peer.id,
                    query,
                    messages,
                })
                .await?;
        }
        Command::Send { text, reply_to, .. } => {
            validate_message(&text).map_err(anyhow::Error::msg)?;
            if let Some(id) = reply_to {
                let target = message_in_peer(client, peer, id).await?;
                if !can_reply(&target) {
                    bail!("На это сообщение нельзя ответить.");
                }
            }
            let input = InputMessage::new().text(text).reply_to(reply_to);
            // A timeout can follow server acceptance: preserve the draft and never retry automatically.
            let message = request(client.send_message(peer, input)).await
                .context("Отправка не подтверждена. Проверьте историю перед повтором, чтобы не отправить дважды.")?;
            if message.peer_id() != peer.id {
                bail!("Ответ Telegram относится к другому чату. Проверьте историю перед повтором.");
            }
            events
                .emit(Event::Sent {
                    peer: peer.id,
                    message: ChatMessage::from(&message),
                })
                .await?;
            events.emit(Event::Changed).await?;
        }
        Command::SendFile {
            path,
            caption,
            photo,
            reply_to,
            mut cancel,
            ..
        } => {
            let input = tokio::select! {
                biased;
                _ = &mut cancel => None,
                result = async {
                    validate_caption(&caption).map_err(anyhow::Error::msg)?;
                    if let Some(id) = reply_to {
                        let target = message_in_peer(client, peer, id).await?;
                        if !can_reply(&target) {
                            bail!("На это сообщение нельзя ответить.");
                        }
                    }
                    media::prepare_file(client, &path, caption, photo, reply_to, events).await
                } => Some(result),
            };
            let Some(input) = input else {
                return events.emit(Event::DownloadCancelled).await;
            };
            let input = input?;
            // Once the send RPC starts its outcome may be unknown. Never cancel it
            // or automatically retry it, since Telegram may already have accepted it.
            if !matches!(
                cancel.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                return events.emit(Event::DownloadCancelled).await;
            }
            events.emit(Event::UploadCommitting).await?;
            let message = request(client.send_message(peer, input))
                .await
                .context("Отправка файла не подтверждена. Проверьте историю перед повтором.")?;
            if message.peer_id() != peer.id {
                bail!("Ответ Telegram относится к другому чату. Проверьте историю перед повтором.");
            }
            events
                .emit(Event::Sent {
                    peer: peer.id,
                    message: ChatMessage::from(&message),
                })
                .await?;
            events.emit(Event::Changed).await?;
        }
        Command::PreviewPhoto { id, cancel, .. } => {
            let result = tokio::select! {
                biased;
                _ = cancel => None,
                result = async {
                    let target = message_in_peer(client, peer, id).await?;
                    let media = downloadable_media(&target).context("Фото недоступно.")?;
                    media::preview(client, &media, events).await
                } => Some(result),
            };
            match result {
                Some(image) => {
                    events
                        .emit(Event::PhotoPreview {
                            peer: peer.id,
                            id,
                            image: image?,
                        })
                        .await?
                }
                None => events.emit(Event::DownloadCancelled).await?,
            }
        }
        Command::Download { id, cancel, .. } => {
            let result = tokio::select! {
                biased;
                _ = cancel => None,
                result = async {
                    let target = message_in_peer(client, peer, id).await?;
                    let media = downloadable_media(&target).context(
                        "Скачивание этого вложения недоступно (тип, размер или защита содержимого).",
                    )?;
                    media::download(client, id, &media, events).await
                } => Some(result),
            };
            match result {
                Some(path) => events.emit(Event::Downloaded { path: path? }).await?,
                None => events.emit(Event::DownloadCancelled).await?,
            }
        }
        Command::Forward {
            mut ids,
            destination,
            ..
        } => {
            if ids.is_empty() || ids.len() > MAX_SELECTION || ids.iter().any(|id| *id <= 0) {
                bail!("Выберите от 1 до 100 сообщений.");
            }
            ids.sort_unstable();
            ids.dedup();
            let destination = *peers
                .get(&destination.id)
                .context("Чат назначения недоступен.")?;
            let sources = request(client.get_messages_by_id(peer, &ids)).await?;
            let valid = sources
                .iter()
                .flatten()
                .filter(|message| message.peer_id() == peer.id && can_forward(message))
                .map(Message::id)
                .collect::<std::collections::HashSet<_>>();
            if ids.iter().any(|id| !valid.contains(id)) {
                bail!("Одно из выбранных сообщений недоступно или запрещено к пересылке.");
            }
            let forwarded = request(client.forward_messages(destination, &ids, peer))
                .await
                .context("Пересылка не подтверждена. Проверьте чат назначения перед повтором.")?;
            let messages: Vec<_> = forwarded
                .into_iter()
                .flatten()
                .filter(|message| message.peer_id() == destination.id)
                .collect();
            events
                .emit(Event::Forwarded {
                    peer: peer.id,
                    ids,
                    confirmed: messages.len(),
                })
                .await?;
            events.emit(Event::Changed).await?;
            for message in messages {
                events
                    .emit(Event::MessageUpdated {
                        peer: destination.id,
                        message: ChatMessage::from(&message),
                        edited: false,
                    })
                    .await?;
            }
        }
        Command::React { id, emoji, .. } => {
            let target = message_in_peer(client, peer, id).await?;
            if !can_reply(&target) {
                bail!("Реакции недоступны для этого сообщения.");
            }
            let reactions = match emoji {
                Some(emoji) if QUICK_REACTIONS.contains(&emoji) => InputReactions::emoticon(emoji),
                Some(_) => bail!("Недоступная реакция."),
                None => InputReactions::remove(),
            };
            request(target.react(reactions)).await?;
            refresh_message(client, peer, id, events).await?;
        }
        Command::PinMessage { id, pinned, .. } => {
            let target = message_in_peer(client, peer, id).await?;
            if target.pinned() != pinned {
                if pinned {
                    request(client.pin_message(peer, id)).await?;
                } else {
                    request(client.unpin_message(peer, id)).await?;
                }
            }
            refresh_message(client, peer, id, events).await?;
        }
        Command::Edit {
            id, original, text, ..
        } => {
            validate_message(&text).map_err(anyhow::Error::msg)?;
            let target = message_in_peer(client, peer, id).await?;
            if !can_edit_text(&target) {
                bail!("Редактирование этого сообщения недоступно.");
            }
            if target.text() != text {
                if target.text() != original {
                    bail!(
                        "Сообщение уже изменилось. Отмените редактирование и откройте его заново."
                    );
                }
                request(client.edit_message(peer, id, text))
                    .await
                    .context("Изменение не подтверждено. Проверьте историю перед повтором.")?;
            }
            events.emit(Event::Edited { peer: peer.id, id }).await?;
            events.emit(Event::Changed).await?;
        }
        Command::Delete { id, .. } => {
            let target = message_in_peer(client, peer, id).await?;
            if !target.outgoing() || !can_reply(&target) {
                bail!("Удаление этого сообщения недоступно.");
            }
            request(client.delete_messages(peer, &[id]))
                .await
                .context("Удаление не подтверждено. Проверьте историю перед повтором.")?;
            events.emit(Event::Deleted { peer: peer.id, id }).await?;
            events.emit(Event::Changed).await?;
        }
        Command::Typing(_) => {
            tokio::time::timeout(
                Duration::from_secs(5),
                client.action(peer).oneshot(
                    grammers_client::tl::enums::SendMessageAction::SendMessageTypingAction,
                ),
            )
            .await
            .context("Не удалось подтвердить статус набора текста за 5 секунд.")??;
        }
        _ => unreachable!(),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn request_stops_after_deadline() {
        let started = tokio::time::Instant::now();
        let error = request(std::future::pending::<Result<(), std::io::Error>>())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("30"));
        assert_eq!(started.elapsed(), Duration::from_secs(30));
    }

    #[tokio::test]
    async fn request_propagates_errors_without_retrying() {
        let error = request(async { Err::<(), _>(std::io::Error::other("connection refused")) })
            .await
            .unwrap_err();
        assert!(error.to_string().contains("connection refused"));
        assert_eq!(
            request(async { Ok::<_, std::io::Error>(42) })
                .await
                .unwrap(),
            42
        );
    }
}
