# Сторонние компоненты

GPL RustGram не меняет лицензии используемых библиотек. Точные версии прямых
и транзитивных зависимостей зафиксированы в `Cargo.lock`; их метаданные можно
получить командой `cargo metadata --locked --format-version 1`.

| Компонент | Назначение | Лицензия прямой зависимости |
| --- | --- | --- |
| grammers-client, grammers-mtsender, grammers-session | Telegram API, MTProto, сессия | MIT OR Apache-2.0 |
| eframe/egui | Нативный интерфейс | MIT OR Apache-2.0 |
| Tokio | Асинхронный runtime | MIT |
| directories | Пути данных на разных ОС | MIT OR Apache-2.0 |
| anyhow | Обработка ошибок | MIT OR Apache-2.0 |
| base64 | Кодирование QR-токена и HTTP Basic | MIT OR Apache-2.0 |
| getrandom | Случайные локальные токены и имена загрузок | MIT OR Apache-2.0 |
| qrcode | Матрица QR-кода | MIT OR Apache-2.0 |
| zeroize | Очистка чувствительных буферов | Apache-2.0 OR MIT |

Поток подключения и входа использует API и пример `dialogs.rs` проекта grammers:
Copyright (c) 2021 Lonami <gh@lonami.dev>. Полный текст MIT:
[licenses/grammers-MIT.txt](licenses/grammers-MIT.txt).

Telegram Desktop: Copyright (c) 2014-2026 The Telegram Desktop Authors.
Референс опубликован под GPLv3 с исключением для OpenSSL. Его C++-исходники,
графика и логотип не включены в RustGram. Статический список 231 страны взят из
`countries/countries_instance.cpp` (ревизия `56643aa011731ba8d51331133c068b581c370bad`,
GPL-3.0-or-later); источник и авторство сохранены в `assets/countries.tsv`. Собственный Rust-код
RustGram распространяется под GPL-3.0-only без этого исключения.

Open Sans Regular и Semibold 3.003 включены из пакета Arch Linux `ttf-opensans`.
Copyright 2020 The Open Sans Project Authors (https://github.com/googlefonts/opensans).
Лицензия SIL OFL 1.1: [assets/fonts/OFL.txt](assets/fonts/OFL.txt). Файлы шрифтов
сохранены без изменений.

Перед распространением бинарных сборок необходимо собрать полные тексты лицензий
и уведомления всех реально включённых транзитивных компонентов для каждой
платформы, включая libsql и оконный стек. Эта таблица не является полным пакетом
уведомлений для бинарного релиза.

- `image` (MIT OR Apache-2.0) и `zune-jpeg`: декодирование JPEG для просмотра фотографий.

- `tokio-rustls`, `rustls` и `webpki-roots`: TLS-транспорт HTTPS CONNECT и проверка сертификатов (лицензии MIT/Apache-2.0/ISC согласно метаданным соответствующих crates).

- `md5`: контрольная сумма файлов в Telegram InputFile (MIT), не криптографическая защита.

- `keyring` (MIT OR Apache-2.0) и `ring` (ISC/Apache-2.0 и связанные уведомления): системное хранилище ключей и AES-GCM для настроек прокси.
