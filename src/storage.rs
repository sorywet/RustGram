// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;

pub struct Storage {
    pub session_path: PathBuf,
    _lock: File,
}

impl Storage {
    pub fn remove_session(&self) -> Result<()> {
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let mut path = self.session_path.as_os_str().to_os_string();
            path.push(suffix);
            match fs::remove_file(PathBuf::from(path)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(error)
                        .context("Вход отозван, но не удалось удалить локальную сессию.");
                }
            }
        }
        Ok(())
    }

    pub fn open() -> Result<Self> {
        let dirs = ProjectDirs::from("org", "RustGram", "RustGram")
            .context("Не удалось определить каталог данных пользователя.")?;
        Self::at(dirs.data_local_dir())
    }

    fn at(directory: &Path) -> Result<Self> {
        if directory.is_symlink() {
            bail!("Каталог RustGram не должен быть символической ссылкой.");
        }
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(directory)
            .context("Не удалось создать каталог RustGram.")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
        let lock = private_file(&directory.join("instance.lock"))?;
        lock.try_lock()
            .context("Другая копия RustGram использует эту сессию.")?;
        let session_path = directory.join("account.session");
        private_file(&session_path)?;
        Ok(Self {
            session_path,
            _lock: lock,
        })
    }
}

fn private_file(path: &Path) -> Result<File> {
    if path.is_symlink() {
        bail!("Файл RustGram не должен быть символической ссылкой.");
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(path)
        .context("Не удалось открыть файл сессии.")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_session_survives_reopen_and_can_be_removed() {
        use grammers_session::{Session, storages::SqliteSession};
        let directory =
            std::env::temp_dir().join(format!("rustgram-sqlite-{}", std::process::id()));
        let storage = Storage::at(&directory).unwrap();
        let session = SqliteSession::open(&storage.session_path).await.unwrap();
        session.set_home_dc_id(4).await.unwrap();
        drop(session);
        let session = SqliteSession::open(&storage.session_path).await.unwrap();
        assert_eq!(session.home_dc_id().unwrap(), 4);
        drop(session);
        storage.remove_session().unwrap();
        assert!(!storage.session_path.exists());
        drop(storage);
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_session() {
        use std::os::unix::fs::symlink;
        let directory =
            std::env::temp_dir().join(format!("rustgram-symlink-{}", std::process::id()));
        let storage = Storage::at(&directory).unwrap();
        let target = directory.join("untouched");
        fs::write(&target, b"private data").unwrap();
        fs::remove_file(&storage.session_path).unwrap();
        symlink(&target, &storage.session_path).unwrap();
        drop(storage);
        assert!(Storage::at(&directory).is_err());
        assert_eq!(fs::read(target).unwrap(), b"private data");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn session_is_private_preserved_and_locked() {
        let directory =
            std::env::temp_dir().join(format!("rustgram-storage-{}", std::process::id()));
        let storage = Storage::at(&directory).unwrap();
        fs::write(&storage.session_path, b"existing session").unwrap();
        assert!(Storage::at(&directory).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&storage.session_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        drop(storage);
        let storage = Storage::at(&directory).unwrap();
        assert_eq!(
            fs::read(&storage.session_path).unwrap(),
            b"existing session"
        );
        drop(storage);
        fs::remove_dir_all(directory).unwrap();
    }
}
