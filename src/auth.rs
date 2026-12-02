// SPDX-License-Identifier: GPL-3.0-only
use anyhow::{Result, bail};
use grammers_client::{Client, SignInError};
use tokio::sync::mpsc;

use crate::{
    backend::{Emitter, request},
    model::{Command, Event, Stage, validate_phone},
};

pub async fn authenticate(
    client: &Client,
    api_hash: &str,
    commands: &mut mpsc::Receiver<Command>,
    events: &Emitter,
) -> Result<bool> {
    if request(client.is_authorized()).await? {
        return Ok(true);
    }
    events.emit(Event::Stage(Stage::Phone)).await?;
    events.emit(Event::Done).await?;
    let mut login = None;
    let mut password_token = None;
    while let Some(command) = commands.recv().await {
        let result: Result<Stage> = async {
            match command {
                Command::Phone(phone) => {
                    validate_phone(&phone).map_err(anyhow::Error::msg)?;
                    login = Some(request(client.request_login_code(&phone, api_hash)).await?);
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
            Ok(Stage::Ready) => return Ok(true),
            Ok(Stage::Setup) => return Ok(false),
            Ok(stage) => events.emit(Event::Stage(stage)).await?,
            Err(error) => events.error(error).await?,
        }
        events.emit(Event::Done).await?;
    }
    Ok(false)
}
