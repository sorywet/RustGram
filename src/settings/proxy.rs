// SPDX-License-Identifier: GPL-3.0-only
use std::net::{IpAddr, SocketAddr};

use super::*;

const FILE: &str = "proxy";
const PROXY_HEADER: &str = "RustGram proxy v2\n";
const LEGACY_HEADER: &str = "RustGram proxy v1\n";
const PROXY_MAX_SIZE: u64 = 32768;
pub const MAX_PROFILES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ProxyKind {
    Socks5,
    Http,
    Https,
}

impl ProxyKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Socks5 => "SOCKS5",
            Self::Http => "HTTP CONNECT",
            Self::Https => "HTTPS CONNECT",
        }
    }

    fn scheme(self) -> &'static str {
        match self {
            Self::Socks5 => "socks5",
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

#[derive(Clone)]
pub struct ProxyConfig {
    pub kind: ProxyKind,
    pub host: String,
    pub port: String,
    pub username: String,
    pub password: Zeroizing<String>,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            kind: ProxyKind::Socks5,
            host: String::new(),
            port: "1080".into(),
            username: String::new(),
            password: Zeroizing::new(String::new()),
        }
    }
}

impl ProxyConfig {
    pub fn address(&self) -> Result<String> {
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
        if let Ok(ip) = host.parse::<IpAddr>() {
            Ok(SocketAddr::new(ip, port).to_string())
        } else if valid_hostname(host) {
            Ok(format!("{host}:{port}"))
        } else {
            bail!("Укажите IP-адрес или имя сервера прокси.");
        }
    }

    pub fn endpoint(&self) -> Result<Zeroizing<String>> {
        let address = self.address()?;
        let scheme = self.kind.scheme();
        let url = if self.username.is_empty() && self.password.is_empty() {
            format!("{scheme}://{address}")
        } else {
            if !valid_credential(&self.username) || !valid_credential(&self.password) {
                bail!("Логин и пароль: 1–255 символов A–Z, a–z, 0–9, -._~");
            }
            format!("{scheme}://{}:{}@{address}", self.username, *self.password)
        };
        Ok(Zeroizing::new(url))
    }

    fn from_url(value: &str) -> Result<Self> {
        let (kind, authority) = if let Some(authority) = value.strip_prefix("socks5://") {
            (ProxyKind::Socks5, authority)
        } else if let Some(authority) = value.strip_prefix("http://") {
            (ProxyKind::Http, authority)
        } else if let Some(authority) = value.strip_prefix("https://") {
            (ProxyKind::Https, authority)
        } else {
            bail!("Поддерживаются SOCKS5, HTTP CONNECT и HTTPS CONNECT.");
        };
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
            kind,
            host: host.into(),
            port: port.into(),
            username: username.into(),
            password: Zeroizing::new(password.into()),
        };
        config.endpoint()?;
        Ok(config)
    }

    pub fn from_link(value: &str) -> Result<Self> {
        let value = value.trim();
        if value.starts_with("socks5://") || value.starts_with("http://") {
            return Self::from_url(value);
        }
        // Telegram's HTTPS share links are distinct from HTTPS proxy addresses.
        if value.starts_with("https://") && !value.starts_with("https://t.me/socks?") {
            return Self::from_url(value);
        }
        let link =
            url::Url::parse(value).map_err(|_| anyhow::anyhow!("Неверная ссылка прокси."))?;
        let supported = matches!(
            (link.scheme(), link.host_str(), link.path()),
            ("tg", Some("socks"), "") | ("https", Some("t.me"), "/socks")
        );
        if !supported
            || !link.username().is_empty()
            || link.password().is_some()
            || link.port().is_some()
            || link.fragment().is_some()
        {
            bail!("Поддерживаются ссылки SOCKS5 Telegram и адреса SOCKS5/HTTP CONNECT.");
        }
        let mut server = None;
        let mut port = None;
        let mut user = None;
        let mut pass = None;
        for (key, value) in link.query_pairs() {
            let slot = match key.as_ref() {
                "server" => &mut server,
                "port" => &mut port,
                "user" => &mut user,
                "pass" => &mut pass,
                _ => bail!("Неизвестный параметр ссылки прокси."),
            };
            if slot.replace(Zeroizing::new(value.into_owned())).is_some() {
                bail!("Повторяющийся параметр ссылки прокси.");
            }
        }
        let config = Self {
            host: server.context("В ссылке нет сервера.")?.to_string(),
            port: port.context("В ссылке нет порта.")?.to_string(),
            username: user.map(|value| value.to_string()).unwrap_or_default(),
            password: pass.unwrap_or_else(|| Zeroizing::new(String::new())),
            kind: ProxyKind::Socks5,
        };
        config.endpoint()?;
        Ok(config)
    }
}

#[derive(Default)]
pub struct ProxyProfiles {
    pub enabled: bool,
    pub selected: Option<usize>,
    pub profiles: Vec<ProxyConfig>,
}

impl ProxyProfiles {
    fn validate(&self) -> Result<()> {
        if self.profiles.len() > MAX_PROFILES
            || self
                .selected
                .is_some_and(|index| index >= self.profiles.len())
            || (self.enabled && self.selected.is_none())
        {
            bail!("Выберите действительный профиль прокси.");
        }
        for config in &self.profiles {
            config.endpoint()?;
        }
        Ok(())
    }

    fn active(self) -> Result<Option<ProxyConfig>> {
        self.validate()?;
        if self.enabled {
            Ok(self.selected.map(|index| self.profiles[index].clone()))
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

pub fn load_proxy() -> Result<ProxyProfiles> {
    load_proxy_at(&config_dir()?)
}

pub fn save_proxy(profiles: &ProxyProfiles) -> Result<()> {
    save_proxy_at(&config_dir()?, profiles)
}

pub fn effective_proxy() -> Result<Option<ProxyConfig>> {
    match std::env::var("RUSTGRAM_PROXY") {
        Ok(value) => Ok(Some(ProxyConfig::from_url(&Zeroizing::new(value))?)),
        Err(std::env::VarError::NotPresent) => load_proxy()?.active(),
        Err(std::env::VarError::NotUnicode(_)) => bail!("Неверный формат RUSTGRAM_PROXY."),
    }
}

fn parse_profiles(content: &str) -> Result<ProxyProfiles> {
    if let Some(body) = content.strip_prefix(LEGACY_HEADER) {
        let (enabled, address) = body
            .strip_suffix('\n')
            .and_then(|body| body.split_once('\n'))
            .context("Неверный формат файла прокси.")?;
        let enabled = match enabled {
            "0" => false,
            "1" => true,
            _ => bail!("Неверный режим прокси."),
        };
        let profiles = if address.is_empty() {
            Vec::new()
        } else {
            vec![ProxyConfig::from_url(address)?]
        };
        let result = ProxyProfiles {
            enabled,
            selected: (!profiles.is_empty()).then_some(0),
            profiles,
        };
        result.validate()?;
        return Ok(result);
    }
    let body = content
        .strip_prefix(PROXY_HEADER)
        .and_then(|body| body.strip_suffix('\n'))
        .context("Неверный формат файла прокси.")?;
    let mut lines = body.split('\n');
    let enabled = match lines.next() {
        Some("0") => false,
        Some("1") => true,
        _ => bail!("Неверный режим прокси."),
    };
    let selected = match lines.next() {
        Some("-") => None,
        Some(value) => Some(value.parse::<usize>().context("Неверный индекс прокси.")?),
        None => bail!("Не указан выбранный профиль."),
    };
    let profiles = lines
        .take(MAX_PROFILES + 1)
        .map(ProxyConfig::from_url)
        .collect::<Result<Vec<_>>>()?;
    let result = ProxyProfiles {
        enabled,
        selected,
        profiles,
    };
    result.validate()?;
    Ok(result)
}

fn load_proxy_at(root: &Path) -> Result<ProxyProfiles> {
    if !check_path(root, "Каталог настроек RustGram")? {
        return Ok(ProxyProfiles::default());
    }
    let path = root.join(FILE);
    if !check_path(&path, "Файл прокси")? {
        return Ok(ProxyProfiles::default());
    }
    if !path.is_file() {
        bail!("Файл прокси недоступен.");
    }
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            bail!("Файл прокси доступен другим пользователям. Установите права 600.");
        }
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(PROXY_MAX_SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > PROXY_MAX_SIZE {
        bail!("Файл прокси слишком большой.");
    }
    parse_profiles(std::str::from_utf8(&bytes).context("Неверный формат файла прокси.")?)
}

fn save_proxy_at(root: &Path, profiles: &ProxyProfiles) -> Result<()> {
    profiles.validate()?;
    ensure_private_dir(root)?;
    let path = root.join(FILE);
    check_path(&path, "Файл прокси")?;
    let temp = root.join(format!(
        ".{FILE}.tmp-{}-{}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let urls = profiles
        .profiles
        .iter()
        .map(ProxyConfig::endpoint)
        .collect::<Result<Vec<_>>>()?;
    write_replace(&temp, &path, |file| {
        file.write_all(PROXY_HEADER.as_bytes())?;
        writeln!(file, "{}", u8::from(profiles.enabled))?;
        writeln!(
            file,
            "{}",
            profiles
                .selected
                .map_or_else(|| "-".into(), |index| index.to_string())
        )?;
        for url in &urls {
            file.write_all(url.as_bytes())?;
            file.write_all(b"\n")?;
        }
        Ok(())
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
            "http://user:pass@proxy.example.org:3128",
            "https://user:pass@proxy.example.org:443",
        ] {
            let config = ProxyConfig::from_url(valid).unwrap();
            assert_eq!(config.endpoint().unwrap().as_str(), valid);
        }
        for invalid in [
            "",
            "ftp://127.0.0.1:1080",
            "mtproxy://127.0.0.1:1080",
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
    fn proxy_profiles_migrate_and_preserve_selection() {
        let root = std::env::temp_dir().join(format!(
            "rustgram-proxy-{}-{}",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        assert!(!load_proxy_at(&root).unwrap().enabled);
        let mut profiles =
            parse_profiles("RustGram proxy v1\n1\nsocks5://user:pass@127.0.0.1:1080\n").unwrap();
        profiles.profiles.push(
            ProxyConfig::from_link("https://t.me/socks?server=example.org&port=1080&user=a&pass=b")
                .unwrap(),
        );
        profiles.selected = Some(1);
        save_proxy_at(&root, &profiles).unwrap();
        let saved = load_proxy_at(&root).unwrap();
        assert_eq!(saved.profiles.len(), 2);
        assert_eq!(saved.active().unwrap().unwrap().host, "example.org");
        profiles.enabled = false;
        save_proxy_at(&root, &profiles).unwrap();
        assert!(load_proxy_at(&root).unwrap().active().unwrap().is_none());
        profiles.enabled = true;
        profiles.selected = None;
        assert!(save_proxy_at(&root, &profiles).is_err());
        assert!(!load_proxy_at(&root).unwrap().enabled);
        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(root.join(FILE)).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(root.join(FILE), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_proxy_at(&root).is_err());
            use std::os::unix::fs::symlink;
            let path = root.join(FILE);
            let target = root.join("target");
            fs::write(&target, b"private").unwrap();
            fs::remove_file(&path).unwrap();
            symlink(&target, &path).unwrap();
            assert!(load_proxy_at(&root).is_err());
            assert!(save_proxy_at(&root, &profiles).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"private");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn telegram_links_are_strict_and_do_not_disclose_credentials() {
        let config =
            ProxyConfig::from_link("tg://socks?server=%3A%3A1&port=1080&user=user&pass=secret")
                .unwrap();
        assert_eq!(config.address().unwrap(), "[::1]:1080");
        for invalid in [
            "https://t.me.evil.org/socks?server=localhost&port=1080",
            "tg://proxy?server=localhost&port=443&secret=secret",
            "tg://socks?server=localhost&port=1080&port=1081&pass=secret",
        ] {
            let error = ProxyConfig::from_link(invalid).err().unwrap().to_string();
            assert!(!error.contains("secret"));
        }
    }
}
