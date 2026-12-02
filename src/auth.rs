// SPDX-License-Identifier: GPL-3.0-only
mod qr;

use anyhow::{Result, bail};
use grammers_client::{Client, SignInError};
use grammers_session::{storages::SqliteSession, updates::UpdatesLike};
use std::collections::VecDeque;
use tokio::sync::mpsc;

use crate::{
    backend::{Emitter, request},
    model::{Command, Credentials, Event, Stage, validate_phone},
};

pub enum Outcome {
    Authorized,
    Cancelled,
    Closed,
}

pub async fn authenticate(
    client: &Client,
    credentials: &Credentials,
    session: &SqliteSession,
    updates: &mut mpsc::Receiver<UpdatesLike>,
    buffered: &mut VecDeque<UpdatesLike>,
    commands: &mut mpsc::Receiver<Command>,
    events: &Emitter,
) -> Result<Outcome> {
    if request(client.is_authorized()).await? {
        return Ok(Outcome::Authorized);
    }
    events.emit(Event::Stage(Stage::Phone)).await?;
    events.emit(Event::Done).await?;
    let mut login = None;
    let mut password_token = None;
    let mut qr_deadline = None;
    loop {
        let (command, foreground) = tokio::select! {
            biased;
            command = commands.recv() => (command, true),
            packet = updates.recv() => {
                let Some(packet) = packet else { bail!("Соединение с Telegram закрыто."); };
                let accepted = qr_deadline.is_some() && qr::has_login_update(&packet);
                if buffered.len() >= 1000 { bail!("Слишком много событий во время входа. Повторите подключение."); }
                buffered.push_back(packet);
                if accepted { (Some(Command::QrLogin), false) } else { continue; }
            }
            _ = tokio::time::sleep_until(qr_deadline.unwrap_or_else(|| tokio::time::Instant::now() + std::time::Duration::from_secs(86400))), if qr_deadline.is_some() => (Some(Command::QrLogin), false),
        };
        let Some(command) = command else {
            return Ok(Outcome::Closed);
        };
        let result: Result<Stage> = async {
            match command {
                Command::QrLogin => {
                    qr_deadline = None;
                    match qr::export(client, credentials, session, events).await {
                        Ok(qr::ResultState::Waiting(deadline)) => { qr_deadline = Some(deadline); Ok(Stage::Qr) }
                        Ok(qr::ResultState::Authorized) => Ok(Stage::Ready),
                        Err(error) if matches!(error.downcast_ref::<grammers_client::InvocationError>(), Some(grammers_client::InvocationError::Rpc(rpc)) if rpc.name == "SESSION_PASSWORD_NEEDED") => {
                            let grammers_client::tl::enums::account::Password::Password(password) = request(client.invoke(&grammers_client::tl::functions::account::GetPassword {})).await?;
                            password_token = Some(grammers_client::client::PasswordToken::new(password));
                            Ok(Stage::Password)
                        }
                        Err(error) => Err(error),
                    }
                }
                Command::UsePhone => {
                    qr_deadline = None;
                    login = None;
                    password_token = None;
                    Ok(Stage::Phone)
                }
                Command::Phone(phone) => {
                    qr_deadline = None;
                    validate_phone(&phone).map_err(anyhow::Error::msg)?;
                    login = Some(request(client.request_login_code(&phone, &credentials.api_hash)).await?);
                    password_token = None;
                    Ok(Stage::Code)
                }
                Command::Code(code) => {
                    let token = login
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("Сначала запросите код."))?;
                    match request(client.sign_in(token, code.trim())).await {
                        Ok(_) => Ok(Stage::Ready),
                        Err(error) => match error.downcast::<SignInError>() {
                            Ok(SignInError::PasswordRequired(token)) => {
                                password_token = Some(token);
                                Ok(Stage::Password)
                            }
                            Ok(error) => Err(error.into()),
                            Err(error) => Err(error),
                        },
                    }
                }
                Command::Password(password) => {
                    let token = password_token
                        .take()
                        .ok_or_else(|| anyhow::anyhow!("Запросите новый код входа."))?;
                    match request(client.check_password(token, password.as_bytes())).await {
                        Ok(_) => Ok(Stage::Ready),
                        Err(error) => match error.downcast::<SignInError>() {
                            Ok(SignInError::InvalidPassword(token)) => {
                                password_token = Some(token);
                                bail!("Неверный пароль двухэтапной проверки.")
                            }
                            other => {
                                events.emit(Event::Stage(Stage::Phone)).await?;
                                match other {
                                    Ok(error) => Err(error.into()),
                                    Err(error) => Err(error),
                                }
                            }
                        },
                    }
                }
                Command::Logout => Ok(Stage::Setup),
                _ => bail!("Завершите вход в аккаунт."),
            }
        }
        .await;
        match result {
            Ok(Stage::Ready) => return Ok(Outcome::Authorized),
            Ok(Stage::Setup) => return Ok(Outcome::Cancelled),
            Ok(stage) => events.emit(Event::Stage(stage)).await?,
            Err(error) => {
                if matches!(error.downcast_ref::<grammers_client::InvocationError>(), Some(grammers_client::InvocationError::Rpc(rpc)) if matches!(rpc.name.as_str(), "API_ID_PUBLISHED_FLOOD" | "API_ID_INVALID" | "API_HASH_INVALID"))
                {
                    bail!(
                        "Telegram отклонил API-данные приложения. Укажите собственные api_id и api_hash RustGram в настройках приложения. Публичные тестовые данные ограничены сервером."
                    );
                }
                events.error(error).await?;
            }
        }
        if foreground {
            events.emit(Event::Done).await?;
        }
    }
}
