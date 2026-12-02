// SPDX-License-Identifier: GPL-3.0-only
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
    message::{InputMessage, Message},
    update::Update,
};
use grammers_mtsender::{ConnectionParams, NoRetries, SenderPool, UpdatesConfiguration};
use grammers_session::{
    storages::SqliteSession,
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

impl Backend {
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
        let Command::Connect(credentials) = command else {
            continue;
        };
        let event = match account(credentials, &mut commands, events).await {
            Ok(AccountEnd::SignedOut) => Event::LoggedOut,
            Ok(AccountEnd::Cancelled) => Event::LoginCancelled,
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
    Closed,
}

async fn account(
    credentials: Credentials,
    commands: &mut mpsc::Receiver<Command>,
    events: &Emitter,
) -> Result<AccountEnd> {
    let storage = Storage::open()?;
    let session = Arc::new(SqliteSession::open(&storage.session_path).await?);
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
            proxy_url: proxy_url(std::env::var("RUSTGRAM_PROXY").ok().as_deref())?,
            ..Default::default()
        },
    );
    let client = Client::new(handle.clone());
    let mut task = tokio::spawn(runner.run());
    let result = async {
        let mut buffered = VecDeque::new();
        match auth::authenticate(&client, &credentials, &session, &mut updates, &mut buffered, commands, events).await? {
            auth::Outcome::Authorized => {},
            auth::Outcome::Cancelled => return Ok(AccountEnd::Cancelled),
            auth::Outcome::Closed => return Ok(AccountEnd::Closed),
        }
        drop(credentials);
        events.emit(Event::Stage(Stage::Ready)).await?;
        let mut peers = HashMap::new();
        match dialogs(&client, &mut peers).await {
            Ok(dialogs) => events.emit(Event::Dialogs(dialogs)).await?,
            Err(error) => events.error(error).await?,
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
        let mut newest = None;
        let mut signed_out = false;
        loop {
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    let background = matches!(command, Command::Typing(_) | Command::Read { .. });
                    if matches!(command, Command::Logout) {
                        match request(client.sign_out()).await {
                            Ok(_) => { signed_out = true; break; }
                            Err(error) => events.error(error).await?,
                        }
                    } else if let Err(error) = execute(&client, command, &mut peers, &mut newest, events).await {
                        events.error(error).await?;
                    }
                    if !background { events.emit(Event::Done).await?; }
                }
                update = stream.next() => {
                    match update? {
                        Update::NewMessage(_) | Update::MessageEdited(_) | Update::MessageDeleted(_) => {
                            events.emit(Event::Changed).await?;
                        }
                        _ => {}
                    }
                }
            }
        }
        if !signed_out {
            request(async { stream.sync_update_state().await.map_err(anyhow::Error::from_boxed) }).await?;
        }
        Ok(if signed_out { AccountEnd::SignedOut } else { AccountEnd::Closed })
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
    drop(session);
    if matches!(result, Ok(AccountEnd::SignedOut)) {
        storage.remove_session()?;
    }
    result
}

async fn dialogs(client: &Client, peers: &mut HashMap<PeerId, PeerRef>) -> Result<Vec<Dialog>> {
    request(async {
        let mut iterator = client.iter_dialogs().limit(PAGE_SIZE);
        let mut dialogs = Vec::new();
        while let Some(dialog) = iterator.next().await? {
            if !supported_peer(dialog.peer()) {
                continue;
            }
            dialogs.push(Dialog {
                peer: dialog.peer_ref(),
                title: dialog.peer().name().unwrap_or("Без имени").to_owned(),
            });
        }
        Ok::<_, grammers_client::InvocationError>(dialogs)
    })
    .await
    .inspect(|dialogs| {
        peers.clear();
        peers.extend(dialogs.iter().map(|dialog| (dialog.peer.id, dialog.peer)));
    })
}

async fn history(client: &Client, peer: PeerRef, before: Option<i32>) -> Result<Vec<Message>> {
    request(async {
        let mut iterator = client.iter_messages(peer).limit(PAGE_SIZE);
        if let Some(before) = before {
            iterator = iterator.offset_id(before);
        }
        let mut messages = Vec::new();
        while let Some(message) = iterator.next().await? {
            messages.push(message);
        }
        messages.reverse();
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

async fn execute(
    client: &Client,
    command: Command,
    peers: &mut HashMap<PeerId, PeerRef>,
    newest: &mut Option<Message>,
    events: &Emitter,
) -> Result<()> {
    if let Command::RefreshDialogs = command {
        return events
            .emit(Event::Dialogs(dialogs(client, peers).await?))
            .await;
    }
    let peer = match &command {
        Command::History { peer, .. }
        | Command::Send { peer, .. }
        | Command::Edit { peer, .. }
        | Command::Delete { peer, .. }
        | Command::Read { peer, .. }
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
            request(client.send_message(peer, input)).await
                .context("Отправка не подтверждена. Проверьте историю перед повтором, чтобы не отправить дважды.")?;
            events.emit(Event::Sent { peer: peer.id }).await?;
            events.emit(Event::Changed).await?;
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
                    bail!("Сообщение уже изменилось. Отмените редактирование и откройте его заново.");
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
        Command::Read { max_id, .. } => {
            if let Some(message) = newest
                .as_ref()
                .filter(|message| message.peer_id() == peer.id && message.id() == max_id)
            {
                request(message.mark_as_read()).await?;
            }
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

// Numeric addresses avoid an additional DNS connection; credentials are deliberately unsupported.
fn proxy_url(value: Option<&str>) -> Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let address = value
        .strip_prefix("socks5://")
        .and_then(|address| address.parse::<std::net::SocketAddr>().ok())
        .filter(|address| address.port() != 0)
        .context("RUSTGRAM_PROXY: укажите socks5://IP:порт без логина и пароля.")?;
    Ok(Some(format!("socks5://{address}")))
}

#[cfg(test)]
mod proxy_tests {
    use super::*;

    #[test]
    fn proxy_is_explicit_numeric_and_does_not_expose_invalid_input() {
        assert_eq!(proxy_url(None).unwrap(), None);
        assert_eq!(
            proxy_url(Some("socks5://127.0.0.1:1337")).unwrap().unwrap(),
            "socks5://127.0.0.1:1337"
        );
        assert!(proxy_url(Some("socks5://[::1]:1337")).is_ok());
        for value in [
            "",
            "http://127.0.0.1:1",
            "socks5://example.org:1",
            "socks5://127.0.0.1:0",
            "socks5://secret@127.0.0.1:1",
        ] {
            let error = proxy_url(Some(value)).unwrap_err().to_string();
            assert!(!error.contains("secret"));
        }
    }
}
