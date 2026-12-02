// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;

mod proxy;

pub use proxy::{
    MAX_PROFILES, ProxyConfig, ProxyKind, ProxyProfiles, effective_proxy, load_proxy, save_proxy,
};

use crate::model::Credentials;
use zeroize::Zeroizing;

const NAME: &str = "api-credentials";
const HEADER: &str = "RustGram API v1\n";
const MAX_SIZE: u64 = 1024;
static TEMP_ID: AtomicUsize = AtomicUsize::new(0);

pub fn load() -> Result<Option<Credentials>> {
    load_at(&config_dir()?)
}

pub fn save(credentials: &Credentials) -> Result<()> {
    save_at(&config_dir()?, credentials)
}

fn config_dir() -> Result<PathBuf> {
    ProjectDirs::from("org", "RustGram", "RustGram")
        .map(|dirs| dirs.config_dir().to_owned())
        .context("Не удалось определить каталог настроек RustGram.")
}

fn load_at(root: &Path) -> Result<Option<Credentials>> {
    if !check_path(root, "Каталог настроек RustGram")? {
        return Ok(None);
    }
    if !root.is_dir() {
        bail!("Каталог настроек RustGram недоступен.");
    }
    let path = root.join(NAME);
    if !check_path(&path, "Файл настроек RustGram")? {
        return Ok(None);
    }
    if !path.is_file() {
        bail!("Файл настроек RustGram недоступен.");
    }

    let mut file = File::open(path).context("Не удалось прочитать настройки RustGram.")?;
    let mut bytes = Zeroizing::new(Vec::new());
    Read::by_ref(&mut file)
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)
        .context("Не удалось прочитать настройки RustGram.")?;
    if bytes.len() as u64 > MAX_SIZE {
        bail!("Файл настроек RustGram слишком большой.");
    }
    let content = std::str::from_utf8(&bytes).context("Неверный формат настроек RustGram.")?;
    let Some(body) = content.strip_prefix(HEADER) else {
        bail!("Неверный формат настроек RustGram.");
    };
    let mut lines = body.split('\n');
    let (Some(id), Some(hash), Some("")) = (lines.next(), lines.next(), lines.next()) else {
        bail!("Неверный формат настроек RustGram.");
    };
    if lines.next().is_some() {
        bail!("Неверный формат настроек RustGram.");
    }
    let credentials = Credentials::parse(id, hash).map_err(anyhow::Error::msg)?;
    if credentials.api_id.to_string() != id || credentials.api_hash.as_str() != hash {
        bail!("Неверный формат настроек RustGram.");
    }
    Ok(Some(credentials))
}

fn save_at(root: &Path, credentials: &Credentials) -> Result<()> {
    let checked = Credentials::parse(&credentials.api_id.to_string(), &credentials.api_hash)
        .map_err(anyhow::Error::msg)?;
    if checked.api_hash.as_str() != credentials.api_hash.as_str() {
        bail!("Неверный api_hash.");
    }
    ensure_private_dir(root)?;
    let path = root.join(NAME);
    check_path(&path, "Файл настроек RustGram")?;
    let temp = root.join(format!(
        ".{NAME}.tmp-{}-{}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    write_replace(&temp, &path, |file| {
        file.write_all(HEADER.as_bytes())?;
        writeln!(file, "{}", credentials.api_id)?;
        file.write_all(credentials.api_hash.as_bytes())?;
        file.write_all(b"\n")
    })
}

fn write_replace(
    temp: &Path,
    path: &Path,
    write_contents: impl FnOnce(&mut File) -> std::io::Result<()>,
) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let mut file = options
        .open(temp)
        .context("Не удалось создать временный файл настроек.")?;
    let written = (|| {
        #[cfg(unix)]
        {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        write_contents(&mut file)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    let result = written.and_then(|()| {
        check_path(path, "Файл настроек RustGram")?;
        fs::rename(temp, path).context("Не удалось заменить настройки RustGram.")
    });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn ensure_private_dir(root: &Path) -> Result<()> {
    check_path(root, "Каталог настроек RustGram")?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    }
    builder
        .create(root)
        .context("Не удалось создать каталог настроек RustGram.")?;
    check_path(root, "Каталог настроек RustGram")?;
    #[cfg(unix)]
    {
        fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn check_path(path: &Path, label: &str) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            bail!("{label} не должен быть символической ссылкой.")
        }
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("Не удалось проверить {label}.")),
    }
}

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        static ID: AtomicUsize = AtomicUsize::new(0);
        std::env::temp_dir().join(format!(
            "rustgram-settings-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ))
    }
    fn creds() -> Credentials {
        Credentials::parse("123", &"a".repeat(32)).unwrap()
    }

    #[test]
    fn persistence_security_and_validation() {
        let root = dir();
        assert!(load_at(&root).unwrap().is_none());
        save_at(&root, &creds()).unwrap();
        let expected = Credentials::parse("456", &"b".repeat(32)).unwrap();
        save_at(&root, &expected).unwrap();
        let actual = load_at(&root).unwrap().unwrap();
        assert_eq!(
            (actual.api_id, actual.api_hash.as_str()),
            (expected.api_id, expected.api_hash.as_str())
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(root.join(NAME)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let path = root.join(NAME);
        let good = fs::read(&path).unwrap();
        let invalid = Credentials {
            api_id: 0,
            api_hash: Zeroizing::new("bad".into()),
        };
        assert!(save_at(&root, &invalid).is_err());
        assert_eq!(fs::read(&path).unwrap(), good);
        for data in [
            "RustGram API v2\n123\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "RustGram API v1\n0\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "RustGram API v1\n123\nbad\n",
            "RustGram API v1\n123\naaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            fs::write(&path, data).unwrap();
            assert!(load_at(&root).is_err());
        }
        fs::write(&path, vec![b'x'; MAX_SIZE as usize + 1]).unwrap();
        assert!(load_at(&root).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let target = root.join("target");
            fs::write(&target, b"keep").unwrap();
            fs::remove_file(&path).unwrap();
            symlink(&target, &path).unwrap();
            assert!(load_at(&root).is_err() && save_at(&root, &creds()).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"keep");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
