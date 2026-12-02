// SPDX-License-Identifier: GPL-3.0-only
use std::future::Future;

use anyhow::{Result, bail};
use grammers_client::{Client, InvocationError, SignInError, client::PasswordToken, tl};

use crate::backend::request;

pub async fn check(client: &Client, password: &[u8]) -> Result<()> {
    refresh_once(|| async {
        let tl::enums::account::Password::Password(parameters) =
            request(client.invoke(&tl::functions::account::GetPassword {})).await?;
        if !parameters.has_password
            || parameters.srp_id.is_none()
            || parameters.srp_b.as_ref().is_none_or(Vec::is_empty)
        {
            bail!("Параметры входа изменились. Вернитесь назад и запросите код заново.");
        }
        if !matches!(
            parameters.current_algo,
            Some(tl::enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(_))
        ) {
            bail!("Этот способ проверки пароля пока не поддерживается RustGram.");
        }
        request(client.check_password(PasswordToken::new(parameters), password))
            .await
            .map(|_| ())
    })
    .await
    .map_err(|error| {
        let message = match error.downcast_ref::<SignInError>() {
            Some(SignInError::InvalidPassword(_)) => {
                Some("Неверный облачный пароль. Попробуйте ещё раз.")
            }
            Some(SignInError::Other(InvocationError::Rpc(rpc))) => match rpc.name.as_str() {
                "SRP_ID_INVALID" => {
                    Some("Telegram не принял новые параметры проверки. Повторите ввод пароля.")
                }
                "SRP_PASSWORD_CHANGED" => Some("Облачный пароль изменён. Введите текущий пароль."),
                "PASSWORD_EMPTY" | "AUTH_KEY_UNREGISTERED" => {
                    Some("Сессия входа истекла. Вернитесь назад и запросите код заново.")
                }
                "FLOOD_WAIT" => Some("Telegram ограничил попытки входа. Подождите и повторите."),
                _ => None,
            },
            _ => None,
        };
        match message {
            Some(message) => error.context(message),
            None => error,
        }
    })
}

fn stale(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref::<SignInError>(), Some(SignInError::Other(InvocationError::Rpc(rpc))) if rpc.name == "SRP_ID_INVALID")
}

async fn refresh_once<F, Fut>(mut attempt: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<()>>,
{
    match attempt().await {
        Err(error) if stale(&error) => attempt().await,
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, collections::VecDeque};

    use super::*;

    fn rpc(name: &str) -> InvocationError {
        InvocationError::Rpc(grammers_mtsender::RpcError {
            code: 400,
            name: name.into(),
            value: None,
            caused_by: None,
        })
    }

    #[tokio::test]
    async fn stale_challenge_refreshes_once_and_succeeds() {
        let calls = Cell::new(0);
        let result = refresh_once(|| {
            calls.set(calls.get() + 1);
            let result = if calls.get() == 1 {
                Err(SignInError::Other(rpc("SRP_ID_INVALID")).into())
            } else {
                Ok(())
            };
            std::future::ready(result)
        })
        .await;
        assert!(result.is_ok());
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn repeated_stale_challenge_stops_after_two_checks() {
        let calls = Cell::new(0);
        let result = refresh_once(|| {
            calls.set(calls.get() + 1);
            std::future::ready(Err(SignInError::Other(rpc("SRP_ID_INVALID")).into()))
        })
        .await;
        assert!(stale(&result.unwrap_err()));
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn wrong_password_network_and_parameter_fetch_errors_are_not_retried() {
        for error in [
            SignInError::Other(rpc("PASSWORD_HASH_INVALID")).into(),
            SignInError::Other(rpc("FLOOD_WAIT")).into(),
            std::io::Error::other("connection lost").into(),
            rpc("SRP_ID_INVALID").into(),
        ] {
            let mut replies = VecDeque::from([Err(error), Ok(())]);
            assert!(
                refresh_once(|| std::future::ready(replies.pop_front().unwrap()))
                    .await
                    .is_err()
            );
            assert_eq!(replies.len(), 1);
        }
    }
}
