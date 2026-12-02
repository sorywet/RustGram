// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context as TaskContext, Poll},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose};
use grammers_client::{Client, media::Media, message::InputMessage};
use tokio::io::{AsyncRead, ReadBuf};

use super::{Emitter, request};
use crate::model::{Event, FILE_LIMIT};

const TRANSFER_TIMEOUT: Duration = Duration::from_secs(180);
const PREVIEW_LIMIT: usize = 12 * 1024 * 1024;

pub(super) async fn preview(
    client: &Client,
    media: &Media,
    events: &Emitter,
) -> Result<eframe::egui::ColorImage> {
    if !matches!(media, Media::Photo(_)) || media.size().is_some_and(|size| size > PREVIEW_LIMIT) {
        bail!("Предпросмотр доступен для обычных фотографий до 12 МиБ.");
    }
    let bytes = tokio::time::timeout(TRANSFER_TIMEOUT, async {
        let mut bytes = Vec::new();
        let mut chunks = client.iter_download(media);
        while let Some(chunk) = request(chunks.next()).await? {
            if bytes.len().saturating_add(chunk.len()) > PREVIEW_LIMIT {
                bail!("Фото превышает лимит предпросмотра.");
            }
            bytes.extend_from_slice(&chunk);
            events
                .emit(Event::TransferProgress {
                    bytes: bytes.len(),
                    total: media.size(),
                })
                .await?;
        }
        Ok::<_, anyhow::Error>(bytes)
    })
    .await
    .context("Не удалось загрузить предпросмотр.")??;
    tokio::task::spawn_blocking(move || decode_preview(&bytes))
        .await
        .context("Декодирование фото прервано.")?
}

fn decode_preview(bytes: &[u8]) -> Result<eframe::egui::ColorImage> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().context("Не удалось декодировать JPEG.")?;
    let image = image.thumbnail(640, 640).into_rgba8();
    let dimensions = [image.width() as usize, image.height() as usize];
    Ok(eframe::egui::ColorImage::from_rgba_unmultiplied(
        dimensions,
        image.as_raw(),
    ))
}

pub(super) async fn prepare_file(
    client: &Client,
    path: &Path,
    caption: String,
    photo: bool,
    reply_to: Option<i32>,
    events: &Emitter,
) -> Result<InputMessage> {
    if !tokio::fs::metadata(path).await?.is_file() {
        bail!("Выберите обычный файл.");
    }
    let file = tokio::fs::File::open(path)
        .await
        .context("Не удалось открыть выбранный файл.")?;
    let info = file.metadata().await?;
    if !info.is_file() || info.len() == 0 || info.len() > FILE_LIMIT as u64 {
        bail!("Выберите обычный непустой файл размером до 64 МиБ.");
    }
    let size = info.len() as usize;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("Недопустимое имя файла.")?
        .to_owned();
    let mut reader = ProgressReader {
        file,
        events,
        read: 0,
        reported: 0,
        total: size,
    };
    events
        .emit(Event::UploadProgress {
            bytes: 0,
            total: size,
        })
        .await?;
    let uploaded = tokio::time::timeout(
        TRANSFER_TIMEOUT,
        client.upload_stream(&mut reader, size, name),
    )
    .await
    .context("Загрузка файла не завершилась за 180 секунд.")?
    .context("Не удалось загрузить файл в Telegram.")?;
    if reader.read != size {
        bail!("Размер файла изменился во время загрузки.");
    }
    let input = InputMessage::new().text(caption).reply_to(reply_to);
    Ok(if photo {
        input.photo(uploaded)
    } else {
        input.document(uploaded)
    })
}

struct ProgressReader<'a> {
    file: tokio::fs::File,
    events: &'a Emitter,
    read: usize,
    reported: usize,
    total: usize,
}

impl AsyncRead for ProgressReader<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.file).poll_read(context, buffer);
        if matches!(result, Poll::Ready(Ok(()))) {
            self.read += buffer.filled().len() - before;
            if self.read == self.total || self.read.saturating_sub(self.reported) >= 256 * 1024 {
                // These are bytes read for upload, not server-confirmed message delivery.
                if self
                    .events
                    .sender
                    .try_send(Event::UploadProgress {
                        bytes: self.read.min(self.total),
                        total: self.total,
                    })
                    .is_ok()
                {
                    self.reported = self.read;
                    self.events.context.request_repaint();
                }
            }
        }
        result
    }
}

pub(super) async fn download(
    client: &Client,
    id: i32,
    media: &Media,
    events: &Emitter,
) -> Result<PathBuf> {
    let directory = directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(Path::to_owned))
        .context("Не удалось определить папку загрузок.")?;
    let name = match media {
        Media::Photo(_) => "photo.jpg",
        Media::Document(document) => document.name().unwrap_or("file.bin"),
        _ => bail!("Этот тип медиа пока не поддерживается."),
    };
    let mut random = [0_u8; 12];
    getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("Нет источника случайных чисел."))?;
    let suffix = general_purpose::URL_SAFE_NO_PAD.encode(random);
    let name = format!("RustGram-{id}-{suffix}-{}", safe_name(name));
    let path = directory.join(name);
    let mut output = NewDownload::create(&path)?;
    let total = media.size();
    let mut received = 0_usize;
    tokio::time::timeout(TRANSFER_TIMEOUT, async {
        let mut chunks = client.iter_download(media);
        while let Some(chunk) = request(chunks.next()).await? {
            received = received
                .checked_add(chunk.len())
                .filter(|size| *size <= FILE_LIMIT)
                .context("Размер вложения превышает 64 МиБ.")?;
            output.write_all(&chunk)?;
            events
                .emit(Event::TransferProgress {
                    bytes: received,
                    total,
                })
                .await?;
        }
        if received == 0 || total.is_some_and(|size| size != received) {
            bail!("Загрузка неполная или медиа недоступно.");
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .context("Скачивание не завершилось за 180 секунд.")??;
    output.finish()
}

fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' ') {
                ch
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']);
    if cleaned.is_empty() {
        "file.bin".into()
    } else {
        cleaned.into()
    }
}

struct NewDownload {
    path: PathBuf,
    file: Option<File>,
    complete: bool,
}

impl NewDownload {
    fn create(path: &Path) -> Result<Self> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(path)
            .context("Не удалось создать файл загрузки.")?;
        Ok(Self {
            path: path.to_owned(),
            file: Some(file),
            complete: false,
        })
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        self.file
            .as_mut()
            .context("Файл загрузки закрыт.")?
            .write_all(bytes)?;
        Ok(())
    }

    fn finish(mut self) -> Result<PathBuf> {
        self.file
            .take()
            .context("Файл загрузки закрыт.")?
            .sync_all()?;
        self.complete = true;
        Ok(self.path.clone())
    }
}

impl Drop for NewDownload {
    fn drop(&mut self) {
        if !self.complete {
            drop(self.file.take());
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_decodes_and_scales_jpeg() {
        let image = image::DynamicImage::new_rgb8(1280, 640);
        let mut encoded = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut encoded, image::ImageFormat::Jpeg)
            .unwrap();
        assert_eq!(
            decode_preview(encoded.get_ref()).unwrap().resolution(),
            [640, 320]
        );
        assert!(decode_preview(b"invalid jpeg").is_err());
    }

    #[test]
    fn file_names_cannot_escape_download_directory() {
        for name in ["../secret", "a/b", "a\\b", "C:\\file", ".", ""] {
            let safe = safe_name(name);
            assert!(!safe.contains(['/', '\\', ':']));
            assert!(!safe.is_empty() && safe != "." && safe != "..");
        }
        assert_eq!(safe_name("photo.jpg"), "photo.jpg");
    }

    #[test]
    fn download_never_overwrites_and_cleans_failed_file() {
        let mut random = [0_u8; 12];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(general_purpose::URL_SAFE_NO_PAD.encode(random));
        fs::create_dir(&root).unwrap();
        let path = root.join("test.bin");
        fs::write(&path, "original").unwrap();
        assert!(NewDownload::create(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        fs::remove_file(&path).unwrap();
        {
            let mut download = NewDownload::create(&path).unwrap();
            download.write_all(b"partial").unwrap();
        }
        assert!(!path.exists());
        let mut download = NewDownload::create(&path).unwrap();
        download.write_all(b"complete").unwrap();
        assert_eq!(download.finish().unwrap(), path);
        assert_eq!(fs::read(&path).unwrap(), b"complete");
        fs::remove_dir_all(root).unwrap();
    }
}
