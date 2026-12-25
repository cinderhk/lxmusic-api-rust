use crate::model::Source;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use tokio::sync::Semaphore;

// Moka 在构造缓存时会拒绝超过 1000 年的 TTL。
const MAX_TTL_SECS: u64 = 1000 * 365 * 24 * 3600;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: Server,
    pub accounts: AccountSettings,
    pub cache: Cache,
    pub kw: Kuwo,
    pub kg: Kugou,
    pub tx: Tencent,
    pub wy: Netease,
    pub mg: Migu,
    pub qishui: Qishui,
    pub media: Media,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    pub listen: SocketAddr,
    pub public_url: String,
    pub signing_keys: Vec<String>,
    pub log_level: String,
    pub log_queue_capacity: usize,
    pub timeout_secs: u64,
    pub max_response_bytes: usize,
    pub max_concurrent_requests: usize,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: "127.0.0.1:10000".parse().unwrap(),
            public_url: "http://127.0.0.1:10000".into(),
            signing_keys: vec![],
            log_level: "info".into(),
            log_queue_capacity: 8192,
            timeout_secs: 12,
            max_response_bytes: 2 * 1024 * 1024,
            max_concurrent_requests: 64,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cache {
    pub max_entries: u64,
    pub url_ttl_secs: u64,
    pub metadata_ttl_secs: u64,
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            max_entries: 10_000,
            url_ttl_secs: 300,
            metadata_ttl_secs: 86_400,
        }
    }
}

#[derive(Clone, PartialEq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kuwo {
    pub enabled: bool,
    pub request_mode: String,
    pub source_list: Vec<String>,
    pub user: String,
}
impl Default for Kuwo {
    fn default() -> Self {
        Self {
            enabled: true,
            request_mode: "signed".into(),
            source_list: vec!["kwradio_ar_6.0.0.9_B_jiakong_vh.apk".into()],
            user: "21c9b91734a63052".into(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Kugou {
    pub enabled: bool,
    pub mid: String,
    pub userid: String,
    pub token: String,
    pub expires_at: u64,
}
impl Default for Kugou {
    fn default() -> Self {
        Self {
            enabled: true,
            mid: "musicapi".into(),
            userid: String::new(),
            token: String::new(),
            expires_at: 0,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tencent {
    pub enabled: bool,
    pub qimei16: String,
    pub qimei36: String,
    pub uin: String,
    pub token: String,
    pub expires_at: u64,
}
impl Default for Tencent {
    fn default() -> Self {
        Self {
            enabled: true,
            qimei16: String::new(),
            qimei36: String::new(),
            uin: String::new(),
            token: String::new(),
            expires_at: 0,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Netease {
    pub enabled: bool,
    pub music_u: String,
    pub expires_at: u64,
}

impl Default for Netease {
    fn default() -> Self {
        Self {
            enabled: true,
            music_u: String::new(),
            expires_at: 0,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Migu {
    pub expires_at: u64,
    pub enabled: bool,
    pub token: String,
    pub uid: String,
    pub device_id: String,
    // A music-site login and the legacy app token have different scopes.
    #[serde(skip)]
    pub(crate) web_session: Option<reqwest::header::HeaderValue>,
}
impl Default for Migu {
    fn default() -> Self {
        Self {
            expires_at: 0,
            enabled: true,
            token: String::new(),
            uid: String::new(),
            device_id: env!("CARGO_PKG_NAME").into(),
            web_session: None,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Qishui {
    pub expires_at: u64,
    pub enabled: bool,
    pub cookie: String,
    pub device_id: String,
    pub install_id: String,
    pub x_helios: String,
    pub x_medusa: String,
}
impl Default for Qishui {
    fn default() -> Self {
        Self {
            expires_at: 0,
            enabled: true,
            cookie: String::new(),
            device_id: String::new(),
            install_id: String::new(),
            x_helios: String::new(),
            x_medusa: String::new(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Media {
    pub max_file_bytes: usize,
    pub cache_bytes: u64,
    pub ttl_secs: u64,
    pub max_downloads: usize,
}
impl Default for Media {
    fn default() -> Self {
        Self {
            max_file_bytes: 64 * 1024 * 1024,
            cache_bytes: 128 * 1024 * 1024,
            ttl_secs: 3600,
            max_downloads: 2,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AccountSettings {
    pub admin_key: String,
    pub trusted_proxies: Vec<IpAddr>,
    pub reload_secs: u64,
    pub check_secs: u64,
    pub warning_secs: u64,
    pub web_refresh_secs: u64,
    pub renew_secs: u64,
    pub webhook_url: String,
    pub renew_url: String,
    pub lx: Option<LxServer>,
}
impl Default for AccountSettings {
    fn default() -> Self {
        Self {
            admin_key: String::new(),
            trusted_proxies: Vec::new(),
            reload_secs: 0,
            check_secs: 3600,
            warning_secs: 21600,
            web_refresh_secs: 86400,
            renew_secs: 0,
            webhook_url: String::new(),
            renew_url: String::new(),
            lx: None,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LxServer {
    pub base_url: String,
    pub user: String,
    pub key: String,
    pub sources: Vec<Source>,
    #[serde(default)]
    pub login_url: String,
}

fn service_url(raw: &str) -> Result<(), String> {
    let u = reqwest::Url::parse(raw).map_err(|_| "Invalid account service URL")?;
    if !matches!(u.scheme(), "https" | "http")
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || u.query().is_some()
    {
        return Err("Account service URL must use HTTP(S) without credentials, query parameters or fragments".into());
    }
    Ok(())
}

impl AccountSettings {
    fn validate(&self, config: &Config) -> Result<(), String> {
        if !self.admin_key.is_empty()
            && (self.admin_key.len() < 16
                || !self.admin_key.bytes().all(|c| c.is_ascii_graphic())
                || config.server.signing_keys.contains(&self.admin_key))
        {
            return Err(
                "accounts.admin_key must contain at least 16 visible ASCII characters and differ from the signing keys".into(),
            );
        }
        for url in [&self.webhook_url, &self.renew_url] {
            if !url.is_empty() {
                service_url(url)?;
            }
        }
        if self.web_refresh_secs != 0 && !(60..=31_536_000).contains(&self.web_refresh_secs) {
            return Err("accounts.web_refresh_secs must be 0 or in 60..=31536000".into());
        }
        if self.renew_secs != 0
            && (self.renew_url.is_empty() || self.renew_secs < 60 || self.renew_secs > 31_536_000)
        {
            return Err(
                "Scheduled renewal requires accounts.renew_url and renew_secs in 60..=31536000"
                    .into(),
            );
        }
        if self.reload_secs > 86400
            || self.check_secs > 31_536_000
            || self.warning_secs > 31_536_000
        {
            return Err("Account reload, check or warning interval is too long".into());
        }
        if let Some(lx) = &self.lx {
            service_url(&lx.base_url)?;
            if !lx.login_url.is_empty() {
                service_url(&lx.login_url)?;
            }
            if lx.sources.is_empty()
                || lx
                    .sources
                    .iter()
                    .any(|s| !matches!(s, Source::Tx | Source::Kg | Source::Wy))
            {
                return Err("accounts.lx.sources must contain at least one source and only supports tx, kg and wy".into());
            }
            if [&lx.user, &lx.key]
                .iter()
                .any(|v| v.trim().is_empty() || !v.bytes().all(|b| b.is_ascii_graphic()))
            {
                return Err("accounts.lx requires a valid user and key".into());
            }
            if (lx.sources.contains(&Source::Tx) && !config.tx.token.is_empty())
                || (lx.sources.contains(&Source::Kg) && !config.kg.token.is_empty())
                || (lx.sources.contains(&Source::Wy) && !config.wy.music_u.is_empty())
            {
                return Err("A source cannot use both a direct account and LX hosting".into());
            }
        }
        Ok(())
    }
}

impl Config {
    pub(crate) fn same_account(&self, other: &Self, source: Source) -> bool {
        match source {
            Source::Kg => {
                self.kg.userid == other.kg.userid
                    && self.kg.token == other.kg.token
                    && self.kg.mid == other.kg.mid
                    && self.kg.expires_at == other.kg.expires_at
            }
            Source::Tx => {
                self.tx.uin == other.tx.uin
                    && self.tx.token == other.tx.token
                    && self.tx.qimei16 == other.tx.qimei16
                    && self.tx.qimei36 == other.tx.qimei36
                    && self.tx.expires_at == other.tx.expires_at
            }
            Source::Wy => {
                self.wy.music_u == other.wy.music_u && self.wy.expires_at == other.wy.expires_at
            }
            Source::Mg => {
                self.mg.token == other.mg.token
                    && self.mg.uid == other.mg.uid
                    && self.mg.device_id == other.mg.device_id
                    && self.mg.expires_at == other.mg.expires_at
            }
            Source::Qishui => {
                self.qishui.cookie == other.qishui.cookie
                    && self.qishui.device_id == other.qishui.device_id
                    && self.qishui.install_id == other.qishui.install_id
                    && self.qishui.expires_at == other.qishui.expires_at
                    && self.qishui.x_helios == other.qishui.x_helios
                    && self.qishui.x_medusa == other.qishui.x_medusa
            }
            Source::Kw => {
                self.kw.user == other.kw.user && self.kw.source_list == other.kw.source_list
            }
        }
    }

    pub fn enabled(&self, source: Source) -> bool {
        match source {
            Source::Kw => self.kw.enabled,
            Source::Kg => self.kg.enabled,
            Source::Tx => self.tx.enabled,
            Source::Wy => self.wy.enabled,
            Source::Mg => self.mg.enabled,
            Source::Qishui => self.qishui.enabled,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.accounts.validate(self)?;
        for (platform, id, token) in [
            ("tx", &self.tx.uin, &self.tx.token),
            ("kg", &self.kg.userid, &self.kg.token),
        ] {
            if !(id.is_empty() && token.is_empty())
                && (id.trim().is_empty() || token.trim().is_empty())
            {
                return Err(format!(
                    "{platform} user ID and token must both be set or both be empty"
                ));
            }
        }
        if !self.wy.music_u.is_empty() && self.wy.music_u.trim().is_empty() {
            return Err("wy.music_u cannot contain only whitespace".into());
        }
        if !matches!(
            self.server.log_level.as_str(),
            "error" | "warn" | "info" | "debug"
        ) {
            return Err("server.log_level must be error, warn, info or debug".into());
        }
        if !(1..=65536).contains(&self.server.log_queue_capacity) {
            return Err("server.log_queue_capacity must be in 1..=65536".into());
        }
        let u = reqwest::Url::parse(&self.server.public_url)
            .map_err(|_| "server.public_url must be an absolute HTTP(S) URL")?;
        if !matches!(u.scheme(), "http" | "https")
            || u.host_str().is_none()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err(
                "server.public_url must use HTTP(S) without credentials, query parameters or fragments"
                    .into(),
            );
        }
        if self.server.timeout_secs == 0
            || self.server.timeout_secs > 60
            || self.server.max_response_bytes < 1024
        {
            return Err(
                "timeout_secs must be in 1..=60 and max_response_bytes must be at least 1024"
                    .into(),
            );
        }
        for (field, count) in [
            (
                "server.max_concurrent_requests",
                self.server.max_concurrent_requests,
            ),
            ("media.max_downloads", self.media.max_downloads),
        ] {
            if !(1..=Semaphore::MAX_PERMITS).contains(&count) {
                return Err(format!("{field} must be in 1..={}", Semaphore::MAX_PERMITS));
            }
        }
        if self.cache.metadata_ttl_secs > MAX_TTL_SECS {
            return Err(format!(
                "cache.metadata_ttl_secs cannot exceed {MAX_TTL_SECS}"
            ));
        }
        if !(1..=MAX_TTL_SECS).contains(&self.media.ttl_secs) {
            return Err(format!("media.ttl_secs must be in 1..={MAX_TTL_SECS}"));
        }
        let keys = &self.server.signing_keys;
        if keys.iter().enumerate().any(|(i, k)| {
            k.len() != 64
                || !k
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || keys[..i].contains(k)
        }) {
            return Err(
                "Signing keys must be unique 64-character lowercase hexadecimal strings".into(),
            );
        }
        if self.kw.enabled && self.kw.source_list.is_empty() {
            return Err("kw.source_list cannot be empty. Use [\"\"] for anonymous mode".into());
        }
        if !matches!(self.kw.request_mode.as_str(), "signed" | "web") {
            return Err("kw.request_mode must be signed or web".into());
        }
        if self.media.max_file_bytes == 0
            || self.media.cache_bytes < self.media.max_file_bytes as u64
        {
            return Err(
                "media.max_file_bytes must be positive and the cache must hold at least one file"
                    .into(),
            );
        }
        Ok(())
    }
}
