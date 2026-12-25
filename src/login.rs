//! Admin-initiated QR and SIM logins. The SDK session never leaves this process.
//! A short-lived ticket identifies a single platform.
use crate::{
    accounts::{Accounts, LoginChange, Mode, Outcome, SOURCES, Selection},
    config::Config,
    database::{Database, storage_error},
    error::{ApiError, Result},
    logging::{CheckDetails, UpstreamLog, sdk},
    model::Source,
};
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD};
use kugou_sdk::{DeviceIdentity, KugouClient, KugouError, Service, Session};
use netease_qq_music_api::{
    MusicClient, MusicClientError,
    client::LoginSession,
    models::{LoginStatus, LoginToken, Platform},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

mod migu;
mod qishui;

static MUSIC: LazyLock<MusicClient> = LazyLock::new(MusicClient::new);
pub fn supports_refresh(source: Source) -> bool {
    matches!(source, Source::Tx | Source::Wy | Source::Kg)
}
pub fn supports_qr(source: Source) -> bool {
    supports_refresh(source) || source == Source::Qishui
}
pub fn supports_login(source: Source) -> bool {
    supports_qr(source) || source == Source::Mg
}
pub fn supports_check(source: Source, mode: Mode) -> bool {
    supports_qr(source) || (source == Source::Mg && mode == Mode::Web)
}

fn qr_image(url: &str) -> Result<String> {
    let svg = qrcode::QrCode::new(url)
        .map_err(|err| service_error().caused_by(&err))?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(300, 300)
        .build();
    Ok(format!(
        "data:image/svg+xml;base64,{}",
        STANDARD.encode(svg)
    ))
}
fn service_error() -> ApiError {
    ApiError::upstream("平台未能完成登录请求，请稍后重试")
}
// SDK errors can contain upstream headers or bodies. Only return a category.
fn music_error(error: MusicClientError) -> ApiError {
    let detail = sdk::music_detail(&error);
    let message = match error {
        MusicClientError::NetworkError(ref e) if e.is_timeout() => {
            return ApiError::new(
                StatusCode::GATEWAY_TIMEOUT,
                "平台登录连接超时，请检查服务器能否直连音乐平台",
            )
            .with_log(detail);
        }
        MusicClientError::NetworkError(ref e) if e.is_connect() => {
            "无法连接音乐平台，请检查服务器的网络和证书"
        }
        MusicClientError::NetworkError(ref e) if e.is_decode() => {
            "平台登录响应格式异常，请稍后重试"
        }
        MusicClientError::TencentMqttLogin(_) => {
            "无法接收 QQ 音乐扫码状态，请检查服务器的 WebSocket 连接"
        }
        MusicClientError::TencentLoginFailed
        | MusicClientError::NeteaseUnexpectedLoginStatus(_) => {
            "平台未完成授权，请在官方 App 检查登录状态后重新扫码"
        }
        _ => "平台登录请求失败，请稍后重试",
    };
    ApiError::upstream(message).with_log(detail)
}
fn kugou_error(err: KugouError) -> ApiError {
    service_error().with_log(sdk::kugou_detail(&err))
}
fn kugou() -> Result<KugouClient> {
    KugouClient::builder()
        .service_url(Service::Login, "https://login.user.kugou.com")
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(kugou_error)
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Login {
    Music(LoginToken),
    Kg(Box<Session>),
    Qishui(qishui::Account),
    Migu(migu::Account),
}
impl Login {
    pub fn source(&self) -> Source {
        match self {
            Self::Music(LoginToken::Netease(_)) => Source::Wy,
            Self::Music(LoginToken::Tencent(_)) => Source::Tx,
            Self::Kg(_) => Source::Kg,
            Self::Qishui(_) => Source::Qishui,
            Self::Migu(_) => Source::Mg,
        }
    }
    pub fn expires_at(&self) -> u64 {
        match self {
            Self::Music(LoginToken::Netease(t)) => t.expires_at(),
            Self::Music(LoginToken::Tencent(t)) => t.expires_at(),
            Self::Kg(_) | Self::Qishui(_) | Self::Migu(_) => None,
        }
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(0)
    }
    // Project the SDK login onto a request-local copy of the service config.
    pub fn apply(&self, config: &mut Config) -> Result<()> {
        fn value(cookie: &str, key: &str) -> Result<String> {
            cookie
                .split(';')
                .filter_map(|p| p.trim().split_once('='))
                .find(|(k, v)| *k == key && !v.is_empty())
                .map(|(_, v)| v.to_owned())
                .ok_or_else(|| ApiError::bad("平台登录信息不完整"))
        }
        match self {
            Self::Qishui(account) => account.apply(&mut config.qishui)?,
            Self::Migu(account) => account.apply(&mut config.mg)?,
            Self::Music(LoginToken::Netease(t)) => {
                config.wy.music_u = value(&t.to_cookie(), "MUSIC_U")?;
                config.wy.expires_at = self.expires_at();
            }
            Self::Music(LoginToken::Tencent(t)) => {
                let cookie = t.to_cookie();
                config.tx.uin = value(&cookie, "uin")?;
                config.tx.token = value(&cookie, "qqmusic_key")?;
                config.tx.expires_at = self.expires_at();
            }
            Self::Kg(session) => {
                if !session.is_authenticated() {
                    return Err(ApiError::bad("酷狗尚未登录"));
                }
                config.kg.mid.clone_from(&session.device.mid);
                config.kg.userid = session.user_id.unwrap_or_default().to_string();
                config.kg.token = session.token.clone().unwrap_or_default();
                config.kg.expires_at = self.expires_at();
            }
        }
        Ok(())
    }
    pub async fn refresh(&self) -> Result<Self> {
        let failed = || ApiError::upstream("刷新未成功，原登录已保留。若授权已过期请重新扫码");
        let login = match self {
            Self::Qishui(_) => return Err(ApiError::bad("汽水登录到期后请重新扫码")),
            Self::Migu(_) => return Err(ApiError::bad("咪咕登录到期后请重新通过手机确认")),
            Self::Music(LoginToken::Netease(token)) => {
                MUSIC
                    .login()
                    .platform(Platform::Netease)
                    .refresh()
                    .token(token)
                    .send()
                    .await
            }
            Self::Music(LoginToken::Tencent(token)) => {
                MUSIC
                    .login()
                    .platform(Platform::Tencent)
                    .refresh()
                    .token(token)
                    .send()
                    .await
            }
            Self::Kg(session) => {
                let mut next = session.clone();
                let reply = kugou()?.auth().refresh_token(&mut next).await;
                sdk::kugou("refresh", &reply);
                let reply = reply.map_err(|err| {
                    let mut error = failed().with_log(sdk::kugou_detail(&err));
                    error.account_issue = Some(kg_error(err));
                    error
                })?;
                if !next.is_authenticated() || next.user_id != session.user_id {
                    return Err(failed().with_log(sdk::kugou_envelope(&reply)));
                }
                return Ok(Self::Kg(next));
            }
        };
        sdk::music(self.source(), "refresh", &login);
        login.map(Self::Music).map_err(|err| {
            let mut error = failed().with_log(sdk::music_detail(&err));
            error.account_issue = match err {
                MusicClientError::MissingRefreshToken => Some(Outcome::Expired),
                MusicClientError::NetworkError(err) => match err.status().map(|s| s.as_u16()) {
                    Some(401) => Some(Outcome::Expired),
                    Some(403) => Some(Outcome::VerificationRequired),
                    _ => None,
                },
                _ => None,
            };
            error
        })
    }
}

fn kg_error(err: KugouError) -> Outcome {
    match err {
        KugouError::SecurityChallenge(_) | KugouError::Http { status: 403, .. } => {
            Outcome::VerificationRequired
        }
        KugouError::Business {
            code: 20017 | 20018 | 35005,
            ..
        }
        | KugouError::AuthenticationRequired
        | KugouError::Http { status: 401, .. } => Outcome::Expired,
        _ => Outcome::TemporaryFailure,
    }
}

pub(crate) async fn check_kg(selected: &Selection, details: &mut CheckDetails) -> Outcome {
    let mut session = match selected.login.as_deref() {
        Some(Login::Kg(s)) => *s.clone(),
        _ => {
            let config = &selected.config.kg;
            let device = match DeviceIdentity::builder().mid(&config.mid).build() {
                Ok(device) => device,
                Err(error) => {
                    details.upstream = UpstreamLog::capture(&error);
                    return Outcome::Unknown;
                }
            };
            let mut s = Session::new(device);
            s.token = Some(config.token.clone());
            s.user_id = config.userid.parse().ok();
            s
        }
    };
    let client = match kugou() {
        Ok(client) => client,
        Err(error) => {
            details.upstream = error.detail();
            return Outcome::TemporaryFailure;
        }
    };
    let expected = session.user_id;
    let reply = client.users().detail(&mut session).await;
    sdk::kugou("check", &reply);
    match reply {
        Ok(reply) => match reply.data.userid {
            Some(uid) if uid != 0 && Some(uid) == expected => Outcome::Valid,
            None if reply.data.nickname.is_some() && expected.is_some() => Outcome::Valid,
            _ => {
                details.upstream = sdk::kugou_envelope(&reply);
                details.user_id_matches = reply
                    .data
                    .userid
                    .zip(expected)
                    .map(|(actual, expected)| actual == expected);
                Outcome::Unknown
            }
        },
        Err(err) => {
            details.upstream = sdk::kugou_detail(&err);
            kg_error(err)
        }
    }
}

pub fn restore(db: &Database, accounts: &Accounts) -> Result<()> {
    for source in SOURCES.into_iter().filter(|s| supports_login(*s)) {
        let Some((bytes, saved)) = db.login(source)? else {
            continue;
        };
        let login: Login = serde_json::from_slice(&bytes).map_err(storage_error)?;
        let s = accounts.for_management(source)?;
        if s.mode == Mode::Lx {
            continue;
        }
        if login.source() != source {
            return Err(crate::database::storage_unavailable());
        }
        login.apply(&mut (*s.config).clone())?;
        accounts.bind(source, Some(login), LoginChange::Restored(saved));
    }
    Ok(())
}

pub fn save(
    db: &Database,
    accounts: &Accounts,
    selected: &Selection,
    login: Option<Login>,
    change: LoginChange,
) -> Result<()> {
    let source = selected.source;
    if let Some(ref account) = login {
        if account.source() != source {
            return Err(ApiError::bad("登录平台不匹配"));
        }
        if account.expires_at() != 0 && account.expires_at() <= crate::providers::epoch() {
            return Err(ApiError::bad("收到的登录信息已过期，请重新登录"));
        }
        let mut config = (*selected.config).clone();
        account.apply(&mut config)?;
        if matches!(change, LoginChange::Refreshed)
            && source == Source::Tx
            && config.tx.uin != selected.config.tx.uin
        {
            return Err(ApiError::bad("账号已更新，请重新操作"));
        }
        db.save_login(
            source,
            Some(&serde_json::to_vec(account).map_err(storage_error)?),
        )?;
    } else {
        db.save_login(source, None)?;
    }
    accounts.bind(source, login, change);
    Ok(())
}

enum Flow {
    Music(LoginSession<'static>),
    Kg { session: Box<Session>, key: String },
    Qishui(Box<qishui::Session>),
    Migu(migu::Pending),
    Confirmed(Login),
}
struct Ticket {
    gate: std::sync::Weak<tokio::sync::Semaphore>,
    id: String,
    deadline: Instant,
    next: Instant,
    flow: Flow,
}
#[derive(Default)]
pub(crate) struct Logins {
    tickets: Mutex<HashMap<Source, Ticket>>,
    next_sim: Mutex<Option<Instant>>,
}
impl Logins {
    pub fn prune(&self) {
        self.tickets
            .lock()
            .unwrap()
            .retain(|_, job| job.deadline > Instant::now());
    }
    pub fn cancel(&self, s: &Selection) {
        self.tickets.lock().unwrap().remove(&s.source);
    }
    pub fn pending(&self, source: Source) -> bool {
        self.tickets
            .lock()
            .unwrap()
            .get(&source)
            .is_some_and(|job| job.deadline > Instant::now())
    }
    pub async fn begin_sim(
        &self,
        db: &Database,
        s: &Selection,
        phone: &str,
        consent: bool,
    ) -> Result<Value> {
        if !consent {
            return Err(ApiError::bad("请确认使用本人的中国移动号码登录"));
        }
        if phone.len() != 11
            || !phone.starts_with('1')
            || !phone.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(ApiError::bad("请输入 11 位中国移动手机号"));
        }
        // Even cancellation, a failed send or another tab must not trigger repeated prompts.
        {
            let mut next = self.next_sim.lock().unwrap();
            let now = Instant::now();
            if let Some(until) = *next
                && until > now
            {
                return Err(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    format!("请在 {} 秒后再发起 SIM 登录", (until - now).as_secs() + 1),
                ));
            }
            *next = Some(now + Duration::from_secs(120));
        }
        self.cancel(s);
        let session = migu::Pending::begin(db, phone).await?;
        let id = self.issue(s, Flow::Migu(session), 120);
        Ok(json!({"status":"waiting","ticket":id,"remaining":120,"retry_ms":3000}))
    }

    pub async fn begin(&self, db: &Database, s: &Selection) -> Result<Value> {
        self.cancel(s);
        let (flow, image) = if s.source == Source::Qishui {
            let (session, url) = qishui::Session::begin(db, s).await?;
            (Flow::Qishui(Box::new(session)), qr_image(&url)?)
        } else if s.source == Source::Kg {
            let device = if let Some(Login::Kg(prev)) = s.login.as_deref() {
                prev.device.clone()
            } else {
                db.device(Source::Kg, || {
                    DeviceIdentity::builder()
                        .device_id(uuid::Uuid::now_v7().to_string())
                        .build()
                        .map_err(kugou_error)
                })
                .await?
            };
            let client = kugou()?;
            let mut session = Box::new(Session::new(device));
            let result = client.auth().qr_key(&mut session).await;
            sdk::kugou("qr_key", &result);
            let result = result.map_err(kugou_error)?;
            let key = ["qrcode", "key", "qrcode_key", "qr"]
                .into_iter()
                .find_map(|key| result.data[key].as_str())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| service_error().with_log(sdk::kugou_envelope(&result)))?
                .to_owned();
            let url = client.auth().qr_login_url(&key).map_err(kugou_error)?;
            (Flow::Kg { session, key }, qr_image(&url)?)
        } else {
            let platform = match s.source {
                Source::Tx => Platform::Tencent,
                Source::Wy => Platform::Netease,
                _ => return Err(ApiError::bad("此平台暂不支持扫码登录")),
            };
            let session = MUSIC.login().session().platform(platform).send().await;
            sdk::music(s.source, "qr_key", &session);
            let session = session.map_err(music_error)?;
            let image = session.qr_code().to_owned();
            if !(image.starts_with("data:image/png;base64,")
                || image.starts_with("data:image/jpeg;base64,"))
            {
                return Err(ApiError::upstream("平台未返回有效二维码"));
            }
            (Flow::Music(session), image)
        };
        let id = self.issue(s, flow, 180);
        let retry_ms = match s.source {
            // QQ 的状态连接在首次调用 session.status() 时才建立。
            Source::Tx => 0,
            Source::Qishui => 3000,
            _ => 2300,
        };
        Ok(
            json!({"status":"waiting","ticket":id,"image":image,"remaining":180,"retry_ms":retry_ms}),
        )
    }
    fn issue(&self, s: &Selection, flow: Flow, ttl: u64) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let now = Instant::now();
        self.tickets.lock().unwrap().insert(
            s.source,
            Ticket {
                gate: std::sync::Arc::downgrade(&s.gate),
                id: id.clone(),
                deadline: now + Duration::from_secs(ttl),
                next: now,
                flow,
            },
        );
        tracing::debug!(
            platform = s.source.as_str(),
            method = if s.source == Source::Mg { "sim" } else { "qr" },
            ttl_secs = ttl,
            "Login challenge created"
        );
        id
    }

    pub async fn proceed(
        &self,
        s: &Selection,
        id: &str,
        op: &str,
    ) -> Result<(Value, Option<Login>)> {
        let key = s.source;
        let expired = || {
            (
                json!({"status": if s.source == Source::Mg { "login_expired" } else { "qr_expired" }}),
                None,
            )
        };
        let mut job = {
            let mut queue = self.tickets.lock().unwrap();
            if queue.get(&key).is_none_or(|t| t.id != id) {
                let ticket_present = queue.contains_key(&key);
                drop(queue);
                tracing::debug!(
                    platform = key.as_str(),
                    ticket_present,
                    "Login challenge unavailable"
                );
                if key == Source::Tx && op != "cancel" {
                    return Ok((json!({"status":"login_ended"}), None));
                }
                return Ok(expired());
            }
            queue.remove(&key).unwrap()
        };
        let changed = !job.gate.ptr_eq(&std::sync::Arc::downgrade(&s.gate));
        let deadline_reached = Instant::now() >= job.deadline;
        if changed || deadline_reached || op == "cancel" {
            tracing::debug!(
                platform = key.as_str(),
                account_changed = changed,
                deadline_reached,
                canceled = op == "cancel",
                "Login challenge ended"
            );
            return Ok(expired());
        }
        if op == "confirm" {
            return match job.flow {
                Flow::Confirmed(login) => Ok((json!({"status":"bound"}), Some(login))),
                _ => {
                    self.tickets.lock().unwrap().insert(key, job);
                    Err(ApiError::bad("请先在手机上确认登录"))
                }
            };
        }
        let status = if let Flow::Confirmed(_) = job.flow {
            "confirmed"
        } else if job.next > Instant::now() {
            "waiting"
        } else {
            job.next = Instant::now() + Duration::from_secs(2);
            match &mut job.flow {
                Flow::Migu(session) => {
                    if let Some(account) = session.poll().await? {
                        job.flow = Flow::Confirmed(Login::Migu(account));
                        "confirmed"
                    } else {
                        job.next = Instant::now() + Duration::from_secs(3);
                        "waiting"
                    }
                }
                Flow::Qishui(session) => {
                    let state = session.poll().await?;
                    job.next = Instant::now() + Duration::from_secs(3);
                    match state {
                        qishui::Progress::Waiting => "waiting",
                        qishui::Progress::Scanned => "scanned",
                        qishui::Progress::SlowDown => {
                            job.next = Instant::now() + Duration::from_secs(5);
                            "slow_down"
                        }
                        qishui::Progress::Expired => return Ok(expired()),
                        qishui::Progress::Confirmed(account) => {
                            job.flow = Flow::Confirmed(Login::Qishui(account));
                            "confirmed"
                        }
                    }
                }
                Flow::Music(session) => {
                    let result = session.status().await;
                    sdk::music(s.source, "qr_status", &result);
                    match result {
                        Ok(LoginStatus::WaitingScan) => "waiting",
                        Ok(LoginStatus::WaitingConfirm) => "scanned",
                        Ok(LoginStatus::QrCodeExpired) => return Ok(expired()),
                        Err(MusicClientError::TencentLoginCanceled) => {
                            return Ok((json!({"status":"login_canceled"}), None));
                        }
                        Ok(LoginStatus::Success(token)) => {
                            job.flow = Flow::Confirmed(Login::Music(token));
                            "confirmed"
                        }
                        Err(e) => return Err(music_error(e)),
                    }
                }
                Flow::Kg { session, key } => {
                    let reply = kugou()?.auth().check_qr(session, key).await;
                    sdk::kugou("qr_status", &reply);
                    let reply = reply.map_err(kugou_error)?;
                    if session.is_authenticated() {
                        job.flow = Flow::Confirmed(Login::Kg(session.clone()));
                        "confirmed"
                    } else {
                        match reply.data["status"].as_i64() {
                            Some(0) => return Ok(expired()),
                            Some(2) => "scanned",
                            _ => "waiting",
                        }
                    }
                }
                Flow::Confirmed(_) => unreachable!(),
            }
        };
        if Instant::now() >= job.deadline {
            tracing::debug!(
                platform = key.as_str(),
                deadline_reached = true,
                "Login challenge ended"
            );
            return Ok(expired());
        }
        if status == "confirmed" {
            job.deadline = job.deadline.min(Instant::now() + Duration::from_secs(60));
        }
        let remaining = job
            .deadline
            .saturating_duration_since(Instant::now())
            .as_secs();
        let retry_ms = job
            .next
            .saturating_duration_since(Instant::now())
            .as_millis()
            + 250;
        self.tickets.lock().unwrap().insert(key, job);
        Ok((
            json!({"status":status,"remaining":remaining,"retry_ms":retry_ms}),
            None,
        ))
    }
}
