// SPDX-License-Identifier: GPL-3.0-only
use anyhow::{Context, Result, bail};
use grammers_client::{Client, tl};

use super::{Emitter, request};
use crate::model::{DeviceAction, DeviceSession, Event};

async fn list(client: &Client) -> Result<(Vec<DeviceSession>, i32)> {
    let tl::enums::account::Authorizations::Authorizations(response) =
        request(client.invoke(&tl::functions::account::GetAuthorizations {})).await?;
    let mut sessions: Vec<_> = response
        .authorizations
        .into_iter()
        .map(|session| {
            let tl::enums::Authorization::Authorization(session) = session;
            DeviceSession {
                hash: session.hash,
                current: session.current,
                unconfirmed: session.unconfirmed,
                name: session.device_model,
                app: format!("{} {}", session.app_name, session.app_version),
                system: format!("{} {}", session.platform, session.system_version),
                location: format!("{} · {}", session.country, session.region),
                last_active: session.date_active,
            }
        })
        .collect();
    sessions.sort_by_key(|session| {
        (
            !session.current,
            !session.unconfirmed,
            std::cmp::Reverse(session.last_active),
        )
    });
    Ok((sessions, response.authorization_ttl_days))
}

pub(super) async fn refresh(client: &Client, events: &Emitter) -> Result<()> {
    let (sessions, ttl_days) = list(client).await?;
    events.emit(Event::Devices { sessions, ttl_days }).await
}

fn validate_action(sessions: &[DeviceSession], hash: i64, action: DeviceAction) -> Result<()> {
    let session = sessions
        .iter()
        .find(|session| session.hash == hash)
        .context("Устройство больше не найдено. Обновите список.")?;
    if session.current {
        bail!("Нельзя завершить или подтвердить текущую сессию из списка устройств.");
    }
    if action == DeviceAction::Confirm && !session.unconfirmed {
        bail!("Сессия уже подтверждена.");
    }
    Ok(())
}

pub(super) async fn manage(client: &Client, hash: i64, action: DeviceAction) -> Result<()> {
    let (sessions, _) = list(client).await?;
    validate_action(&sessions, hash, action)?;
    let accepted = match action {
        DeviceAction::Revoke => {
            request(client.invoke(&tl::functions::account::ResetAuthorization { hash })).await?
        }
        DeviceAction::Confirm => {
            request(
                client.invoke(&tl::functions::account::ChangeAuthorizationSettings {
                    hash,
                    confirmed: true,
                    encrypted_requests_disabled: None,
                    call_requests_disabled: None,
                }),
            )
            .await?
        }
    };
    if !accepted {
        bail!("Telegram не подтвердил операцию с устройством.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(hash: i64, current: bool, unconfirmed: bool) -> DeviceSession {
        DeviceSession {
            hash,
            current,
            unconfirmed,
            name: String::new(),
            app: String::new(),
            system: String::new(),
            location: String::new(),
            last_active: 0,
        }
    }

    #[test]
    fn current_and_missing_sessions_are_protected() {
        let sessions = [
            session(1, true, false),
            session(2, false, false),
            session(3, false, true),
        ];
        for action in [DeviceAction::Revoke, DeviceAction::Confirm] {
            assert!(validate_action(&sessions, 1, action).is_err());
            assert!(validate_action(&sessions, 4, action).is_err());
            assert!(validate_action(&sessions, 3, action).is_ok());
        }
        assert!(validate_action(&sessions, 2, DeviceAction::Confirm).is_err());
        assert!(validate_action(&sessions, 2, DeviceAction::Revoke).is_ok());
    }
}
