// SPDX-License-Identifier: GPL-3.0-only
use std::net::{IpAddr, SocketAddr};

use super::*;

const FILE: &str = "proxy";
const PROXY_HEADER: &str = "RustGram proxy v1\n";

pub struct ProxyConfig {
    pub enabled: bool,
    pub host: String,
    pub port: String,
    pub username: String,
    pub password: Zeroizing<String>,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: "1080".into(),
            username: String::new(),
            password: Zeroizing::new(String::new()),
        }
    }
}

impl ProxyConfig {
    fn endpoint(&self) -> Result<Zeroizing<String>> {
        let host = self.host.trim();
        let host = if let Some(ip) = host.strip_prefix('[') {
            let ip = ip.strip_suffix(']').context("Неверный IPv6-адрес.")?;
            if ip.parse::<std::net::Ipv6Addr>().is_err() {
                bail!("Неверный IPv6-адрес.");
            }
            ip
        } else {
            host
        };
        let port = self
            .port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .context("Укажите порт от 1 до 65535.")?;
        let address = if let Ok(ip) = host.parse::<IpAddr>() {
            SocketAddr::new(ip, port).to_string()
        } else if valid_hostname(host) {
            format!("{host}:{port}")
        } else {
            bail!("Укажите IP-адрес или имя сервера SOCKS5.");
        };
        let url = if self.username.is_empty() && self.password.is_empty() {
            format!("socks5://{address}")
        } else {
            if !valid_credential(&self.username) || !valid_credential(&self.password) {
                bail!("Логин и пароль: 1–255 символов A–Z, a–z, 0–9, -._~");
            }
            format!("socks5://{}:{}@{address}", self.username, *self.password)
        };
        Ok(Zeroizing::new(url))
    }

    fn from_url(value: &str) -> Result<Self> {
        let authority = value
            .strip_prefix("socks5://")
            .context("Поддерживается только прокси SOCKS5.")?;
        let (credentials, address) = authority
            .rsplit_once('@')
            .map_or((None, authority), |(auth, address)| (Some(auth), address));
        let (host, port) = address
            .rsplit_once(':')
            .context("Укажите сервер и порт SOCKS5.")?;
        let (username, password) = match credentials {
            Some(auth) => {
                let (username, password) =
                    auth.split_once(':').context("Укажите логин и пароль.")?;
                if !valid_credential(username) || !valid_credential(password) {
                    bail!("Неверный формат авторизации SOCKS5.");
                }
                (username, password)
            }
            None => ("", ""),
        };
        let config = Self {
            enabled: true,
            host: host.into(),
            port: port.into(),
            username: username.into(),
            password: Zeroizing::new(password.into()),
        };
        config.endpoint()?;
        Ok(config)
    }

    fn connection_url(&self) -> Result<Option<String>> {
        if self.enabled {
            Ok(Some(self.endpoint()?.as_str().to_owned()))
        } else {
            Ok(None)
        }
    }
}

fn valid_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn valid_credential(value: &str) -> bool {
    (1..=255).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte))
}

pub fn load_proxy() -> Result<ProxyConfig> {
    load_proxy_at(&config_dir()?)
}

pub fn save_proxy(config: &ProxyConfig) -> Result<()> {
    save_proxy_at(&config_dir()?, config)
}

pub fn effective_proxy() -> Result<Option<String>> {
    match std::env::var("RUSTGRAM_PROXY") {
        Ok(value) => ProxyConfig::from_url(&value)?.connection_url(),
        Err(std::env::VarError::NotPresent) => load_proxy()?.connection_url(),
        Err(std::env::VarError::NotUnicode(_)) => bail!("Неверный формат RUSTGRAM_PROXY."),
    }
}

fn load_proxy_at(root: &Path) -> Result<ProxyConfig> {
    if !check_path(root, "Каталог настроек RustGram")? {
        return Ok(ProxyConfig::default());
    }
    let path = root.join(FILE);
    if !check_path(&path, "Файл прокси")? {
        return Ok(ProxyConfig::default());
    }
    if !path.is_file() {
        bail!("Файл прокси недоступен.");
    }
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)?
        .take(MAX_SIZE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SIZE {
        bail!("Файл прокси слишком большой.");
    }
    let content = std::str::from_utf8(&bytes).context("Неверный формат файла прокси.")?;
    let (enabled, url) = content
        .strip_prefix(PROXY_HEADER)
        .and_then(|body| body.strip_suffix('\n'))
        .and_then(|body| body.split_once('\n'))
        .context("Неверный формат файла прокси.")?;
    let mut config = match (enabled, url) {
        ("0", "") => ProxyConfig::default(),
        ("0" | "1", url) => ProxyConfig::from_url(url)?,
        _ => bail!("Неверный формат файла прокси."),
    };
    config.enabled = enabled == "1";
    Ok(config)
}

fn save_proxy_at(root: &Path, config: &ProxyConfig) -> Result<()> {
    let url = if config.enabled {
        config.endpoint()?
    } else {
        // Disabling must remain possible even when the previous input was invalid.
        config
            .endpoint()
            .unwrap_or_else(|_| Zeroizing::new(String::new()))
    };
    ensure_private_dir(root)?;
    let path = root.join(FILE);
    check_path(&path, "Файл прокси")?;
    let temp = root.join(format!(
        ".{FILE}.tmp-{}-{}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    write_replace(&temp, &path, |file| {
        file.write_all(PROXY_HEADER.as_bytes())?;
        writeln!(file, "{}", u8::from(config.enabled))?;
        file.write_all(url.as_bytes())?;
        file.write_all(b"\n")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks5_validation_and_error_redaction() {
        for valid in [
            "socks5://127.0.0.1:1080",
            "socks5://[::1]:1080",
            "socks5://proxy.example.org:1080",
            "socks5://user:pass@127.0.0.1:1080",
        ] {
            let config = ProxyConfig::from_url(valid).unwrap();
            assert_eq!(config.connection_url().unwrap().as_deref(), Some(valid));
        }
        for invalid in [
            "",
            "http://127.0.0.1:1080",
            "socks5://127.0.0.1:0",
            "socks5://127.0.0.1:65536",
            "socks5://example.org/path:1080",
            "socks5://[example.org]:1080",
            "socks5://secret@127.0.0.1:1080",
            "socks5://user:secret%40@127.0.0.1:1080",
        ] {
            let error = ProxyConfig::from_url(invalid).err().unwrap().to_string();
            assert!(!error.contains("secret"));
        }
    }

    #[test]
    fn proxy_roundtrip_preserves_disabled_address() {
        let root = std::env::temp_dir().join(format!(
            "rustgram-proxy-{}-{}",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        assert!(!load_proxy_at(&root).unwrap().enabled);
        let mut config = ProxyConfig::from_url("socks5://user:pass@127.0.0.1:1080").unwrap();
        save_proxy_at(&root, &config).unwrap();
        assert_eq!(
            load_proxy_at(&root).unwrap().connection_url().unwrap(),
            config.connection_url().unwrap()
        );
        config.enabled = false;
        save_proxy_at(&root, &config).unwrap();
        let saved = load_proxy_at(&root).unwrap();
        assert!(saved.connection_url().unwrap().is_none());
        assert_eq!(saved.host, "127.0.0.1");
        assert_eq!(saved.password.as_str(), "pass");
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(root.join(FILE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(root.join(FILE), "invalid").unwrap();
        assert!(load_proxy_at(&root).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let path = root.join(FILE);
            let target = root.join("target");
            fs::write(&target, b"private").unwrap();
            fs::remove_file(&path).unwrap();
            symlink(&target, &path).unwrap();
            assert!(load_proxy_at(&root).is_err());
            assert!(save_proxy_at(&root, &config).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"private");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
