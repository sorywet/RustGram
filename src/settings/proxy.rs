// SPDX-License-Identifier: GPL-3.0-only
use std::{
    net::{IpAddr, SocketAddr},
    sync::Mutex,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::aead;

use super::*;

const FILE: &str = "proxy";
const PROXY_HEADER: &str = "RustGram proxy v2\n";
const LEGACY_HEADER: &str = "RustGram proxy v1\n";
const PROXY_MAX_SIZE: u64 = 65536;
const LEGACY_MAX_SIZE: usize = 32768;
const ENCRYPTED_HEADER: &str = "RustGram proxy v3 encrypted\n";
const PUBLIC_HEADER: &str = "RustGram proxy v3 public\n";
const SERVICE: &str = "RustGram.ProxyVault.v3";
static VAULT_LOCK: Mutex<()> = Mutex::new(());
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
    let _guard = VAULT_LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("Хранилище прокси недоступно."))?;
    load_proxy_at(&config_dir()?, &NativeVault)
}

pub fn save_proxy(profiles: &ProxyProfiles) -> Result<()> {
    let _guard = VAULT_LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("Хранилище прокси недоступно."))?;
    save_proxy_at(&config_dir()?, profiles, &NativeVault)
}

trait Vault {
    fn put(&self, id: &str, secret: &[u8]) -> Result<()>;
    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>>;
    fn remove(&self, id: &str);
}

struct NativeVault;

impl NativeVault {
    fn entry(id: &str) -> Result<keyring::Entry> {
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        bail!("Системное хранилище недоступно на этой ОС.");
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        keyring::Entry::new(SERVICE, id)
            .map_err(|_| anyhow::anyhow!("Не удалось открыть системное хранилище прокси."))
    }
}

impl Vault for NativeVault {
    fn put(&self, id: &str, secret: &[u8]) -> Result<()> {
        Self::entry(id)?
            .set_secret(secret)
            .map_err(|_| anyhow::anyhow!("Не удалось сохранить ключ прокси в системном хранилище."))
    }

    fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
        Self::entry(id)?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(|_| {
                anyhow::anyhow!("Разблокируйте системное хранилище: ключ прокси недоступен.")
            })
    }

    fn remove(&self, id: &str) {
        if let Ok(entry) = Self::entry(id) {
            let _ = entry.delete_credential();
        }
    }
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

fn read_proxy_file(root: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    if !check_path(root, "Каталог настроек RustGram")? {
        return Ok(None);
    }
    let path = root.join(FILE);
    if !check_path(&path, "Файл прокси")? {
        return Ok(None);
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
    Ok(Some(bytes))
}

fn has_credentials(profiles: &ProxyProfiles) -> bool {
    profiles
        .profiles
        .iter()
        .any(|config| !config.username.is_empty() || !config.password.is_empty())
}

fn serialize_profiles(profiles: &ProxyProfiles) -> Result<Zeroizing<Vec<u8>>> {
    profiles.validate()?;
    let mut bytes = Zeroizing::new(Vec::new());
    bytes.extend_from_slice(PROXY_HEADER.as_bytes());
    writeln!(&mut *bytes, "{}", u8::from(profiles.enabled))?;
    writeln!(
        &mut *bytes,
        "{}",
        profiles
            .selected
            .map_or_else(|| "-".into(), |index| index.to_string())
    )?;
    for config in &profiles.profiles {
        bytes.extend_from_slice(config.endpoint()?.as_bytes());
        bytes.push(b'\n');
    }
    if bytes.len() > LEGACY_MAX_SIZE {
        bail!("Настройки прокси слишком велики.");
    }
    Ok(bytes)
}

fn encrypted_id(content: &str) -> Result<Option<&str>> {
    let Some(body) = content.strip_prefix(ENCRYPTED_HEADER) else {
        return Ok(None);
    };
    let id = body
        .split('\n')
        .next()
        .context("Нет идентификатора ключа.")?;
    if id.len() != 22
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        bail!("Неверный идентификатор ключа прокси.");
    }
    Ok(Some(id))
}

fn decode_v3(content: &str, vault: &impl Vault) -> Result<ProxyProfiles> {
    if let Some(body) = content.strip_prefix(PUBLIC_HEADER) {
        let profiles = parse_profiles(body)?;
        if has_credentials(&profiles) {
            bail!("Открытый файл v3 не должен содержать учётные данные.");
        }
        return Ok(profiles);
    }
    let id = encrypted_id(content)?.context("Неверный формат защищённых настроек.")?;
    let body = content.strip_prefix(ENCRYPTED_HEADER).unwrap();
    let mut lines = body
        .strip_suffix('\n')
        .context("Неверный формат защищённых настроек.")?
        .split('\n');
    let _ = lines.next();
    let nonce = URL_SAFE_NO_PAD
        .decode(lines.next().context("Нет nonce.")?)
        .map_err(|_| anyhow::anyhow!("Неверный nonce."))?;
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce)
        .map_err(|_| anyhow::anyhow!("Неверный nonce."))?;
    let mut ciphertext = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(lines.next().context("Нет шифртекста.")?)
            .map_err(|_| anyhow::anyhow!("Неверный шифртекст."))?,
    );
    if lines.next().is_some() {
        bail!("Лишние данные в защищённых настройках.");
    }
    let secret = vault.get(id)?;
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &secret)
            .map_err(|_| anyhow::anyhow!("Неверный ключ прокси."))?,
    );
    let aad = format!("{ENCRYPTED_HEADER}{id}");
    let plaintext = key
        .open_in_place(nonce, aead::Aad::from(aad.as_bytes()), &mut ciphertext)
        .map_err(|_| anyhow::anyhow!("Защищённые настройки прокси повреждены или ключ неверен."))?;
    parse_profiles(std::str::from_utf8(plaintext).context("Неверный формат защищённых настроек.")?)
}

fn load_proxy_at(root: &Path, vault: &impl Vault) -> Result<ProxyProfiles> {
    let Some(bytes) = read_proxy_file(root)? else {
        return Ok(ProxyProfiles::default());
    };
    let content = std::str::from_utf8(&bytes).context("Неверный формат файла прокси.")?;
    if content.starts_with(ENCRYPTED_HEADER) || content.starts_with(PUBLIC_HEADER) {
        return decode_v3(content, vault);
    }
    // A legacy profile is not used until its migration has succeeded.
    let profiles = parse_profiles(content)?;
    save_proxy_at(root, &profiles, vault)?;
    Ok(profiles)
}

fn save_proxy_at(root: &Path, profiles: &ProxyProfiles, vault: &impl Vault) -> Result<()> {
    let mut plaintext = serialize_profiles(profiles)?;
    ensure_private_dir(root)?;
    let path = root.join(FILE);
    check_path(&path, "Файл прокси")?;
    let old = read_proxy_file(root)?;
    let old_id = match old.as_ref() {
        Some(bytes) => {
            encrypted_id(std::str::from_utf8(bytes).context("Неверный формат файла прокси.")?)?
                .map(str::to_owned)
        }
        None => None,
    };
    // Do not replace an inaccessible encrypted configuration with a fresh empty one.
    if let Some(bytes) = &old
        && old_id.is_some()
    {
        decode_v3(std::str::from_utf8(bytes)?, vault)?;
    }
    let temp = root.join(format!(
        ".{FILE}.tmp-{}-{}",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let mut new_id = None;
    let stored = if has_credentials(profiles) {
        let mut random_id = [0; 16];
        let mut nonce = [0; 12];
        let mut secret = Zeroizing::new([0; 32]);
        for bytes in [&mut random_id[..], &mut nonce[..], &mut secret[..]] {
            getrandom::fill(bytes)
                .map_err(|_| anyhow::anyhow!("Нет источника случайных чисел."))?;
        }
        let id = URL_SAFE_NO_PAD.encode(random_id);
        let key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, &secret[..])
                .map_err(|_| anyhow::anyhow!("Не удалось создать ключ прокси."))?,
        );
        let aad = format!("{ENCRYPTED_HEADER}{id}");
        key.seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad.as_bytes()),
            &mut *plaintext,
        )
        .map_err(|_| anyhow::anyhow!("Не удалось зашифровать настройки прокси."))?;
        vault.put(&id, &secret[..])?;
        if !vault
            .get(&id)
            .is_ok_and(|saved| saved.as_slice() == &secret[..])
        {
            vault.remove(&id);
            bail!("Системное хранилище не подтвердило сохранение ключа.");
        }
        let text = format!(
            "{ENCRYPTED_HEADER}{id}\n{}\n{}\n",
            URL_SAFE_NO_PAD.encode(nonce),
            URL_SAFE_NO_PAD.encode(&*plaintext)
        );
        new_id = Some(id);
        Zeroizing::new(text.into_bytes())
    } else {
        let mut bytes = Zeroizing::new(PUBLIC_HEADER.as_bytes().to_vec());
        bytes.extend_from_slice(&plaintext);
        bytes
    };
    let result = write_replace(&temp, &path, |file| file.write_all(&stored));
    match result {
        Ok(()) => {
            if let Some(id) = old_id {
                vault.remove(&id);
            }
            Ok(())
        }
        Err(error) => {
            if let Some(id) = new_id {
                vault.remove(&id);
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };

    #[derive(Default)]
    struct TestVault {
        keys: RefCell<HashMap<String, Zeroizing<Vec<u8>>>>,
        unavailable: Cell<bool>,
    }

    impl Vault for TestVault {
        fn put(&self, id: &str, secret: &[u8]) -> Result<()> {
            if self.unavailable.get() {
                bail!("Хранилище недоступно.");
            }
            self.keys
                .borrow_mut()
                .insert(id.into(), Zeroizing::new(secret.to_vec()));
            Ok(())
        }
        fn get(&self, id: &str) -> Result<Zeroizing<Vec<u8>>> {
            if self.unavailable.get() {
                bail!("Хранилище недоступно.");
            }
            self.keys.borrow().get(id).cloned().context("Нет ключа.")
        }
        fn remove(&self, id: &str) {
            self.keys.borrow_mut().remove(id);
        }
    }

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
        let vault = TestVault::default();
        assert!(!load_proxy_at(&root, &vault).unwrap().enabled);
        let mut profiles =
            parse_profiles("RustGram proxy v1\n1\nsocks5://user:pass@127.0.0.1:1080\n").unwrap();
        profiles.profiles.push(
            ProxyConfig::from_link("https://t.me/socks?server=example.org&port=1080&user=a&pass=b")
                .unwrap(),
        );
        profiles.selected = Some(1);
        save_proxy_at(&root, &profiles, &vault).unwrap();
        let ciphertext = fs::read_to_string(root.join(FILE)).unwrap();
        assert!(ciphertext.starts_with(ENCRYPTED_HEADER));
        assert!(!ciphertext.contains("user:pass"));
        assert_eq!(vault.keys.borrow().len(), 1);
        vault.unavailable.set(true);
        assert!(load_proxy_at(&root, &vault).is_err());
        assert!(save_proxy_at(&root, &profiles, &vault).is_err());
        assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), ciphertext);
        vault.unavailable.set(false);
        let saved = load_proxy_at(&root, &vault).unwrap();
        assert_eq!(saved.profiles.len(), 2);
        assert_eq!(saved.active().unwrap().unwrap().host, "example.org");
        profiles.enabled = false;
        save_proxy_at(&root, &profiles, &vault).unwrap();
        assert!(
            load_proxy_at(&root, &vault)
                .unwrap()
                .active()
                .unwrap()
                .is_none()
        );
        profiles.enabled = true;
        profiles.selected = None;
        assert!(save_proxy_at(&root, &profiles, &vault).is_err());
        assert!(!load_proxy_at(&root, &vault).unwrap().enabled);
        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(root.join(FILE)).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(root.join(FILE), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_proxy_at(&root, &vault).is_err());
            use std::os::unix::fs::symlink;
            let path = root.join(FILE);
            let target = root.join("target");
            fs::write(&target, b"private").unwrap();
            fs::remove_file(&path).unwrap();
            symlink(&target, &path).unwrap();
            assert!(load_proxy_at(&root, &vault).is_err());
            assert!(save_proxy_at(&root, &profiles, &vault).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"private");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_migration_is_fail_closed_and_authenticated() {
        let root = std::env::temp_dir().join(format!(
            "rustgram-vault-{}-{}",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        ensure_private_dir(&root).unwrap();
        let legacy = "RustGram proxy v1\n1\nsocks5://user:pass@127.0.0.1:1080\n";
        write_replace(&root.join("tmp"), &root.join(FILE), |file| {
            file.write_all(legacy.as_bytes())
        })
        .unwrap();
        let vault = TestVault::default();
        vault.unavailable.set(true);
        assert!(load_proxy_at(&root, &vault).is_err());
        assert_eq!(fs::read_to_string(root.join(FILE)).unwrap(), legacy);
        vault.unavailable.set(false);
        assert!(load_proxy_at(&root, &vault).unwrap().enabled);
        let encrypted = fs::read_to_string(root.join(FILE)).unwrap();
        assert!(encrypted.starts_with(ENCRYPTED_HEADER));
        let mut lines: Vec<_> = encrypted.lines().map(str::to_owned).collect();
        let mut data = URL_SAFE_NO_PAD.decode(&lines[3]).unwrap();
        data[0] ^= 1;
        lines[3] = URL_SAFE_NO_PAD.encode(data);
        let tampered = format!("{}\n", lines.join("\n"));
        assert!(decode_v3(&tampered, &vault).is_err());
        assert!(decode_v3(&format!("{PUBLIC_HEADER}{legacy}"), &vault).is_err());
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
