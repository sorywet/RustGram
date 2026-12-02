// SPDX-License-Identifier: GPL-3.0-only
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use grammers_client::{Client, peer::User, tl};
use grammers_session::{
    Session,
    storages::SqliteSession,
    types::{PeerInfo, UpdateState, UpdatesState},
    updates::UpdatesLike,
};
use zeroize::Zeroizing;

use crate::{
    backend::{Emitter, request},
    model::{Credentials, Event},
};

pub enum ResultState {
    Waiting(tokio::time::Instant),
    Authorized,
}

pub fn has_login_update(packet: &UpdatesLike) -> bool {
    let updates: &[tl::enums::Update] = match packet {
        UpdatesLike::Updates(tl::enums::Updates::Updates(updates)) => &updates.updates,
        UpdatesLike::Updates(tl::enums::Updates::Combined(updates)) => &updates.updates,
        UpdatesLike::Updates(tl::enums::Updates::UpdateShort(update)) => {
            std::slice::from_ref(&update.update)
        }
        _ => return false,
    };
    updates
        .iter()
        .any(|update| matches!(update, tl::enums::Update::LoginToken))
}

pub async fn export(
    client: &Client,
    credentials: &Credentials,
    session: &SqliteSession,
    events: &Emitter,
) -> Result<ResultState> {
    let mut response = request(client.invoke(&tl::functions::auth::ExportLoginToken {
        api_id: credentials.api_id,
        api_hash: credentials.api_hash.to_string(),
        except_ids: Vec::new(),
    }))
    .await?;
    for _ in 0..5 {
        match response {
            tl::enums::auth::LoginToken::Token(token) => {
                let lifetime = lifetime(token.expires, SystemTime::now())?;
                if token.token.is_empty() || token.token.len() > 512 {
                    bail!("Telegram вернул некорректный код входа.");
                }
                events
                    .emit(Event::QrCode {
                        url: login_url(&token.token),
                        expires: token.expires,
                    })
                    .await?;
                return Ok(ResultState::Waiting(tokio::time::Instant::now() + lifetime));
            }
            tl::enums::auth::LoginToken::MigrateTo(migration) => {
                if !(1..=5).contains(&migration.dc_id) {
                    bail!("Telegram вернул неизвестный дата-центр для входа.");
                }
                session.set_home_dc_id(migration.dc_id).await?;
                response = request(client.invoke_in_dc(
                    migration.dc_id,
                    &tl::functions::auth::ImportLoginToken {
                        token: migration.token,
                    },
                ))
                .await?;
            }
            tl::enums::auth::LoginToken::Success(success) => {
                initialize_session(client, session, success.authorization).await?;
                return Ok(ResultState::Authorized);
            }
        }
    }
    bail!("Telegram слишком много раз перенаправил вход. Повторите подключение.")
}

fn login_url(token: &[u8]) -> Zeroizing<String> {
    Zeroizing::new(format!(
        "tg://login?token={}",
        URL_SAFE_NO_PAD.encode(token)
    ))
}

fn lifetime(expires: i32, now: SystemTime) -> Result<Duration> {
    let timestamp = u64::try_from(expires).context("Telegram вернул некорректный срок QR-кода.")?;
    let duration = (UNIX_EPOCH + Duration::from_secs(timestamp))
        .duration_since(now)
        .context("QR-код уже истёк. Проверьте часы компьютера и обновите код.")?;
    if duration > Duration::from_secs(3600) {
        bail!("Проверьте часы компьютера: срок QR-кода слишком большой.");
    }
    Ok(duration)
}

async fn initialize_session(
    client: &Client,
    session: &SqliteSession,
    authorization: tl::enums::auth::Authorization,
) -> Result<()> {
    let tl::enums::auth::Authorization::Authorization(authorization) = authorization else {
        bail!("Создайте аккаунт в официальном приложении Telegram.");
    };
    let user = User::from_raw(client, authorization.user);
    let peer = user
        .to_ref()
        .await
        .map_err(anyhow::Error::from_boxed)?
        .context("Telegram не вернул данные текущего пользователя.")?;
    session
        .cache_peer(PeerInfo::User {
            id: user.id().bare_id_unchecked(),
            auth: Some(peer.auth),
            bot: Some(user.is_bot()),
            is_self: Some(true),
        })
        .await?;
    let tl::enums::updates::State::State(state) =
        request(client.invoke(&tl::functions::updates::GetState {})).await?;
    session
        .set_update_state(UpdateState::All(UpdatesState {
            pts: state.pts,
            qts: state.qts,
            date: state.date,
            seq: state.seq,
            channels: Vec::new(),
        }))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_uses_url_safe_base64_without_padding() {
        assert_eq!(&*login_url(&[251, 255]), "tg://login?token=-_8");
    }

    #[test]
    fn token_expiration_rejects_expired_negative_and_unreasonable_values() {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        assert_eq!(lifetime(1030, now).unwrap(), Duration::from_secs(30));
        assert!(lifetime(999, now).is_err());
        assert!(lifetime(-1, now).is_err());
        assert!(lifetime(5000, now).is_err());
    }

    #[test]
    fn recognizes_short_login_update_without_polling() {
        let packet = UpdatesLike::Updates(
            tl::types::UpdateShort {
                update: tl::enums::Update::LoginToken,
                date: 0,
            }
            .into(),
        );
        assert!(has_login_update(&packet));
        assert!(!has_login_update(&UpdatesLike::ConnectionClosed));
    }
}
