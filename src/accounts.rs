//! 账号状态与播放请求分离。锁只保护快照切换和状态更新，网络操作在锁外执行。
use crate::{
    config::{AccountSettings, Config, Kuwo},
    error::{ApiError, Result},
    login::{self, Login},
    model::Source,
    providers::epoch,
};
use axum::http::StatusCode;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;

pub(crate) const SOURCES: [Source; 6] = [
    Source::Tx,
    Source::Kg,
    Source::Wy,
    Source::Mg,
    Source::Qishui,
    Source::Kw,
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Unknown,
    Valid,
    TemporaryFailure,
    Expired,
    VerificationRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Anonymous,
    Manual,
    Direct,
    Web,
    Lx,
}

// Captured under the account lock so a later login cannot change the warning.
pub(crate) struct RefreshFailure {
    pub event: &'static str,
    pub state: Outcome,
    pub expires_at: u64,
    pub attempts: u32,
    pub next_renew: Option<u64>,
    pub retry_after_secs: Option<u64>,
}

pub(crate) enum Job {
    Check,
    Renew,
}

#[derive(Clone, Copy)]
pub(crate) enum LoginChange {
    Manual,
    Restored(u64),
    Refreshed,
}

#[derive(Serialize)]
struct Entry {
    #[serde(skip)]
    generation: u64,
    mode: Mode,
    paused: bool,
    status: Outcome,
    expires_at: u64,
    last_check: u64,
    last_success: u64,
    next_check: u64,
    failures: u32,
    expiring: bool,
    renew_attempts: u32,
    next_renew: u64,
    last_renew: u64,
    #[serde(skip)]
    login: Option<Arc<Login>>,
    #[serde(skip)]
    loaded_at: u64,
    #[serde(skip)]
    revision: u64,
    #[serde(skip)]
    gate: Arc<Semaphore>,
}
impl Entry {
    fn new(mode: Mode, expires_at: u64) -> Self {
        Self {
            generation: 1,
            mode,
            paused: false,
            status: Outcome::Unknown,
            expires_at,
            last_check: 0,
            last_success: 0,
            next_check: 0,
            failures: 0,
            expiring: false,
            renew_attempts: 0,
            next_renew: 0,
            last_renew: 0,
            login: None,
            loaded_at: epoch(),
            revision: 0,
            gate: Arc::new(Semaphore::new(1)),
        }
    }

    fn available(&self) -> bool {
        !self.paused
            && !matches!(
                self.status,
                Outcome::Expired | Outcome::VerificationRequired
            )
    }

    fn schedule_web_refresh(&mut self, settings: &AccountSettings, source: Source) {
        if self.mode != Mode::Web
            || !login::supports_refresh(source)
            || settings.web_refresh_secs == 0
        {
            return;
        }
        self.next_renew = if self.expires_at == 0 {
            self.loaded_at.saturating_add(settings.web_refresh_secs)
        } else {
            // A short-lived replacement must not immediately trigger another refresh.
            let lifetime = self.expires_at.saturating_sub(self.loaded_at);
            self.expires_at
                .saturating_sub(settings.warning_secs.min(lifetime / 2))
                .max(self.loaded_at.saturating_add(60))
                .min(self.expires_at)
        };
    }

    fn invalidate(&mut self, outcome: Outcome, now: u64) {
        self.status = outcome;
        self.generation += 1;
        self.revision += 1;
        self.expiring = false;
        // Block playback immediately. Only the saved login's refresh grant can recover it.
        if self.mode == Mode::Web
            && outcome == Outcome::Expired
            && self.next_renew != 0
            && self.renew_attempts == 0
        {
            // A replacement rejected by the very next check needs user intervention.
            self.next_renew = if self.last_renew > 0 && now.saturating_sub(self.last_renew) < 60 {
                0
            } else {
                now
            };
        }
    }

    fn due(&self, settings: &AccountSettings, online: bool, now: u64) -> Option<Job> {
        if self.mode == Mode::Web
            && !self.paused
            && self.status != Outcome::VerificationRequired
            && self.next_renew != 0
            && self.next_renew <= now
        {
            return Some(Job::Renew);
        }
        if !self.available() {
            return None;
        }
        let periodic =
            settings.renew_secs > 0 && now.saturating_sub(self.loaded_at) >= settings.renew_secs;
        if self.mode == Mode::Direct
            && (self.expiring || periodic || self.renew_attempts > 0)
            && self.next_renew <= now
            && !settings.renew_url.is_empty()
        {
            Some(Job::Renew)
        } else if self.next_check <= now
            && settings.check_secs > 0
            && online
            && matches!(self.mode, Mode::Direct | Mode::Web)
        {
            Some(Job::Check)
        } else {
            None
        }
    }

    fn notice(&self, source: Source, event: &str) -> Value {
        let mut notice = json!({"event":event,"source":source,"status":self.status,
            "expires_at":self.expires_at,"time":epoch()});
        if self.mode == Mode::Web && login::supports_refresh(source) {
            notice["next_renew"] = json!(self.next_renew);
            notice["renew_attempts"] = json!(self.renew_attempts);
        }
        notice
    }

    fn configured(config: &Config, source: Source) -> Self {
        if source == Source::Kw {
            let configured = config.kw.source_list.iter().any(|s| !s.trim().is_empty());
            return Self::new(
                if configured {
                    Mode::Manual
                } else {
                    Mode::Anonymous
                },
                0,
            );
        }
        if config
            .accounts
            .lx
            .as_ref()
            .is_some_and(|lx| lx.sources.contains(&source))
        {
            return Self::new(Mode::Lx, 0);
        }
        let expires_at = match source {
            Source::Tx if !config.tx.token.is_empty() => config.tx.expires_at,
            Source::Kg if !config.kg.token.is_empty() => config.kg.expires_at,
            Source::Wy if !config.wy.music_u.is_empty() => config.wy.expires_at,
            Source::Mg if !config.mg.token.is_empty() => config.mg.expires_at,
            Source::Qishui if !config.qishui.cookie.is_empty() => config.qishui.expires_at,
            _ => return Self::new(Mode::Anonymous, 0),
        };
        Self::new(Mode::Direct, expires_at)
    }
}

// 一个请求使用同一份快照。重新登录或手动操作前发出的请求不能修改新账号。
pub(crate) struct Selection {
    pub config: Arc<Config>,
    pub source: Source,
    pub mode: Mode,
    pub login: Option<Arc<Login>>,
    pub paused: bool,
    pub expired: bool,
    revision: u64,
    pub gate: Arc<Semaphore>,
}
struct Inner {
    config: Arc<Config>,
    entries: HashMap<Source, Entry>,
    notices: VecDeque<Value>,
    last_reload: u64,
    reload_failed: bool,
}
impl Inner {
    fn send(&mut self, event: Value) {
        tracing::info!(
            platform = event["source"].as_str(),
            event = event["event"].as_str(),
            state = event["status"].as_str(),
            expires_at = event["expires_at"].as_u64().filter(|&t| t > 0),
            next_renew = event["next_renew"].as_u64().filter(|&t| t > 0),
            renew_attempts = event["renew_attempts"].as_u64().filter(|&n| n > 0),
            "Account status"
        );
        if self.config.accounts.webhook_url.is_empty() {
            return;
        }
        if self.notices.len() >= 256 {
            self.notices.pop_front();
        }
        self.notices.push_back(event);
    }
    fn tick(&mut self, source: Source) {
        let now = epoch();
        let Some(entry) = self.entries.get_mut(&source) else {
            return;
        };
        if entry.expires_at == 0 || !entry.available() {
            return;
        }
        let event = if entry.expires_at <= now {
            entry.invalidate(Outcome::Expired, now);
            "expired"
        } else if !entry.expiring && entry.expires_at - now <= self.config.accounts.warning_secs {
            entry.expiring = true;
            "expiring"
        } else {
            return;
        };
        let notice = entry.notice(source, event);
        self.send(notice);
    }
}

pub(crate) struct Accounts(Mutex<Inner>);

fn backoff(n: u32) -> u64 {
    match n {
        0 | 1 => 60,
        2 => 300,
        3 => 1800,
        _ => 7200,
    }
}

impl Accounts {
    pub fn new(config: Arc<Config>) -> Self {
        let entries = SOURCES
            .into_iter()
            .map(|s| (s, Entry::configured(&config, s)))
            .collect();
        Self(Mutex::new(Inner {
            config,
            entries,
            notices: VecDeque::new(),
            last_reload: epoch(),
            reload_failed: false,
        }))
    }
    pub fn config(&self) -> Arc<Config> {
        self.0.lock().unwrap().config.clone()
    }

    pub fn bind(&self, source: Source, login: Option<Login>, change: LoginChange) {
        let mut inner = self.0.lock().unwrap();
        let mut next = if let Some(value) = login {
            let mut e = Entry::new(Mode::Web, value.expires_at());
            e.login = Some(Arc::new(value));
            match change {
                LoginChange::Restored(saved) => e.loaded_at = saved.min(e.loaded_at),
                LoginChange::Refreshed => e.last_renew = e.loaded_at,
                LoginChange::Manual => {}
            }
            e.schedule_web_refresh(&inner.config.accounts, source);
            e
        } else {
            Entry::configured(&inner.config, source)
        };
        let entry = inner.entries.get_mut(&source).unwrap();
        next.paused = entry.paused;
        next.generation = entry.generation + 1;
        *entry = next;
        tracing::debug!(
            platform = source.as_str(),
            event = match change {
                LoginChange::Restored(_) => "restored",
                LoginChange::Refreshed => "refreshed",
                LoginChange::Manual if entry.login.is_some() => "saved",
                LoginChange::Manual => "removed",
            },
            expires_at = entry.expires_at,
            next_renew = entry.next_renew,
            "Login storage"
        );
        if matches!(change, LoginChange::Refreshed) {
            let notice = entry.notice(source, "refreshed");
            inner.send(notice);
        }
    }

    pub fn generation(&self, source: Source) -> u64 {
        let mut inner = self.0.lock().unwrap();
        inner.tick(source);
        inner.entries[&source].generation
    }

    pub fn for_request(&self, source: Source) -> Result<Selection> {
        self.snapshot(source, true)
    }

    // 管理操作需要允许选择已暂停或已失效的账号，才能恢复或重新登录。
    pub fn for_management(&self, source: Source) -> Result<Selection> {
        self.snapshot(source, false)
    }

    fn snapshot(&self, source: Source, require_available: bool) -> Result<Selection> {
        let mut inner = self.0.lock().unwrap();
        inner.tick(source);
        let config = inner.config.clone();
        let entry = inner
            .entries
            .get(&source)
            .ok_or_else(|| ApiError::bad("平台不参与账号管理"))?;
        if require_available && !entry.available() {
            tracing::debug!(
                platform = source.as_str(),
                paused = entry.paused,
                state = json!(entry.status).as_str(),
                "Account unavailable"
            );
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "账号不可用，请检查平台登录状态",
            ));
        }
        let config = if let Some(login) = &entry.login {
            let mut scoped = (*config).clone();
            login.apply(&mut scoped)?;
            Arc::new(scoped)
        } else {
            config
        };
        Ok(Selection {
            config,
            source,
            mode: entry.mode,
            login: entry.login.clone(),
            paused: entry.paused,
            expired: entry.expires_at != 0 && entry.expires_at <= epoch(),
            revision: entry.revision,
            gate: entry.gate.clone(),
        })
    }

    pub fn report_issue(&self, s: &Selection, issue: Outcome) {
        self.record(s, issue, false, None);
    }

    pub fn finish_check(&self, s: &Selection, outcome: Outcome, retry_after_secs: Option<u64>) {
        self.record(s, outcome, true, retry_after_secs);
    }

    fn record(&self, s: &Selection, outcome: Outcome, probe: bool, retry_after_secs: Option<u64>) {
        let mut inner = self.0.lock().unwrap();
        let interval = inner.config.accounts.check_secs;
        let entry = inner.entries.get_mut(&s.source).unwrap();
        if !Arc::ptr_eq(&entry.gate, &s.gate)
            || entry.revision != s.revision
            || entry.paused
            || (!probe && !entry.available())
        {
            tracing::debug!(
                platform = s.source.as_str(),
                paused = entry.paused,
                current = Arc::ptr_eq(&entry.gate, &s.gate) && entry.revision == s.revision,
                "Account result discarded"
            );
            return;
        }
        let previous = entry.status;
        let now = epoch();
        // 明确过期后，网络故障或无法确认的响应不能使账号恢复可用。
        if !entry.available() && outcome != Outcome::Valid {
            entry.last_check = now;
            tracing::debug!(
                platform = s.source.as_str(),
                state = json!(entry.status).as_str(),
                "Existing account restriction retained"
            );
            return;
        }
        entry.last_check = now;
        entry.status = outcome;
        if outcome == Outcome::TemporaryFailure {
            entry.failures = entry.failures.saturating_add(1);
        } else {
            entry.failures = 0;
        }
        if outcome == Outcome::Valid {
            entry.last_success = now;
        }
        entry.next_check = if interval == 0 {
            0
        } else if entry.failures > 0 {
            now + retry_after_secs.unwrap_or_else(|| backoff(entry.failures))
        } else {
            now + interval
        };
        let event = match outcome {
            Outcome::Expired | Outcome::VerificationRequired => {
                entry.invalidate(outcome, now);
                if outcome == Outcome::Expired {
                    "expired"
                } else {
                    "verification_required"
                }
            }
            Outcome::TemporaryFailure if entry.failures == 3 => "degraded",
            Outcome::Valid
                if matches!(
                    previous,
                    Outcome::Expired | Outcome::VerificationRequired | Outcome::TemporaryFailure
                ) =>
            {
                entry.generation += 1;
                entry.revision += 1;
                "recovered"
            }
            _ => return,
        };
        let notice = entry.notice(s.source, event);
        inner.send(notice);
    }

    pub fn set_paused(&self, source: Source, paused: bool) -> Result<()> {
        let mut inner = self.0.lock().unwrap();
        let entry = inner
            .entries
            .get_mut(&source)
            .ok_or_else(|| ApiError::bad("平台不参与账号管理"))?;
        entry.paused = paused;
        entry.revision += 1;
        // 暂停和恢复不能清除已失效或待验证的状态。
        if !paused && entry.available() {
            entry.status = Outcome::Unknown;
            entry.next_check = 0;
            entry.failures = 0;
        }
        entry.generation += 1;
        let event = entry.notice(source, if paused { "paused" } else { "resumed" });
        inner.send(event);
        // 账号可能在暂停期间到期。恢复后允许刷新登录，但不能用过期账号播放。
        if !paused {
            inner.tick(source);
        }
        Ok(())
    }

    pub fn set_signing_keys(&self, keys: Vec<String>) {
        let mut inner = self.0.lock().unwrap();
        Arc::make_mut(&mut inner.config).server.signing_keys = keys;
    }

    // Apply only the committed Kuwo settings, leaving unrelated pending edits alone.
    pub fn set_kuwo(&self, kw: Kuwo) {
        let mut inner = self.0.lock().unwrap();
        let new = Config {
            kw,
            ..(*inner.config).clone()
        };
        Self::apply_platforms(&mut inner, new);
    }

    pub fn reload(&self, saved: Config) -> Result<bool> {
        let mut inner = self.0.lock().unwrap();
        // Pending listener, cache and scheduler changes must not prevent platform reloads.
        let new = Config {
            kw: saved.kw,
            tx: saved.tx,
            kg: saved.kg,
            wy: saved.wy,
            mg: saved.mg,
            qishui: saved.qishui,
            ..(*inner.config).clone()
        };
        new.validate().map_err(|err| {
            ApiError::bad("读取或校验配置失败，继续使用已有配置")
                .with_log(crate::logging::UpstreamLog::text(&err))
        })?;
        if inner.reload_failed {
            tracing::info!("Account reload recovered");
            inner.reload_failed = false;
        }
        Ok(Self::apply_platforms(&mut inner, new))
    }

    fn apply_platforms(inner: &mut Inner, new: Config) -> bool {
        let old = inner.config.clone();
        if *old == new {
            return false;
        }
        for (source, changed) in [
            (Source::Kw, old.kw != new.kw),
            (Source::Tx, old.tx != new.tx),
            (Source::Kg, old.kg != new.kg),
            (Source::Wy, old.wy != new.wy),
            (Source::Mg, old.mg != new.mg),
            (Source::Qishui, old.qishui != new.qishui),
        ] {
            if !changed {
                continue;
            }
            let entry = inner.entries.get_mut(&source).unwrap();
            entry.generation += 1;
            // 后台登录覆盖配置。仅修改启用开关时，保留当前账号的检查结果与暂停状态。
            if entry.mode != Mode::Web && !old.same_account(&new, source) {
                let mut updated = Entry::configured(&new, source);
                updated.generation = entry.generation;
                if entry.renew_attempts > 0 && updated.mode == Mode::Direct {
                    let now = epoch();
                    let remaining = updated.expires_at.saturating_sub(now);
                    if remaining > 0 && remaining <= new.accounts.warning_secs {
                        updated.next_renew = now + (remaining / 2).max(60);
                    }
                }
                *entry = updated;
            }
            inner.send(json!({"event":"reloaded","source":source,"time":epoch()}));
        }
        inner.config = Arc::new(new);
        inner.last_reload = epoch();
        true
    }

    pub fn reload_error(&self) {
        let mut inner = self.0.lock().unwrap();
        if !inner.reload_failed {
            inner.send(json!({"event":"reload_failed","time":epoch()}));
        }
        inner.reload_failed = true;
    }

    pub fn summary(&self) -> Value {
        let mut inner = self.0.lock().unwrap();
        let mut platforms = Vec::new();
        for source in SOURCES {
            inner.tick(source);
            let entry = &inner.entries[&source];
            let online = login::supports_check(source, entry.mode);
            platforms.push(
                json!({"source":source,"enabled": inner.config.enabled(source),
                "online":online,"supports_qr":login::supports_qr(source),
                "supports_sim":source==Source::Mg,
                "supports_refresh":login::supports_refresh(source),
                "account":entry}),
            );
        }
        let settings = &inner.config.accounts;
        let login = settings.lx.as_ref().map(|lx| {
            if lx.login_url.is_empty() {
                format!("{}/admin/music-login", lx.base_url.trim_end_matches('/'))
            } else {
                lx.login_url.clone()
            }
        });
        json!({"platforms":platforms,"last_reload":inner.last_reload,"reload_failed":inner.reload_failed,
            "login_url":login,"check_secs":settings.check_secs,"reload_secs":settings.reload_secs,
            "web_refresh_secs":settings.web_refresh_secs,
            "renew_enabled":!settings.renew_url.is_empty(),"renew_secs":settings.renew_secs,
            "webhook":!settings.webhook_url.is_empty()})
    }

    pub fn due(&self) -> Vec<Source> {
        let mut inner = self.0.lock().unwrap();
        let now = epoch();
        let mut work = Vec::new();
        for source in SOURCES {
            if !inner.config.enabled(source) {
                continue;
            }
            inner.tick(source);
            let entry = &inner.entries[&source];
            if entry
                .due(
                    &inner.config.accounts,
                    login::supports_check(source, entry.mode),
                    now,
                )
                .is_some()
            {
                work.push(source);
            }
        }
        work
    }

    // 上一个任务可能批量更新配置。获得账号执行权后，按当前状态重新决定是否需要执行。
    pub fn scheduled_job(&self, selected: &Selection) -> Option<Job> {
        let inner = self.0.lock().unwrap();
        let entry = inner.entries.get(&selected.source)?;
        if !Arc::ptr_eq(&entry.gate, &selected.gate) || entry.revision != selected.revision {
            return None;
        }
        entry.due(
            &inner.config.accounts,
            login::supports_check(selected.source, selected.mode),
            epoch(),
        )
    }

    pub fn can_refresh(&self, selected: &Selection) -> bool {
        let inner = self.0.lock().unwrap();
        let entry = &inner.entries[&selected.source];
        Arc::ptr_eq(&entry.gate, &selected.gate)
            && inner.config.enabled(selected.source)
            && !entry.paused
            && entry.status != Outcome::VerificationRequired
    }

    pub fn refresh_failed(
        &self,
        selected: &Selection,
        issue: Option<Outcome>,
        automatic: bool,
    ) -> Option<RefreshFailure> {
        let mut inner = self.0.lock().unwrap();
        let entry = inner.entries.get_mut(&selected.source).unwrap();
        if !Arc::ptr_eq(&entry.gate, &selected.gate)
            || entry.paused
            || entry.status == Outcome::VerificationRequired
        {
            return None;
        }
        let now = epoch();
        let event = match issue {
            Some(Outcome::VerificationRequired) => {
                entry.invalidate(Outcome::VerificationRequired, now);
                "verification_required"
            }
            Some(Outcome::Expired) => {
                entry.invalidate(Outcome::Expired, now);
                entry.next_renew = 0;
                "refresh_rejected"
            }
            _ if automatic => {
                entry.renew_attempts += 1;
                if entry.renew_attempts >= 4 {
                    entry.next_renew = 0;
                    "refresh_failed"
                } else {
                    entry.next_renew = now + backoff(entry.renew_attempts);
                    "refresh_retry"
                }
            }
            _ => return None,
        };
        let next_renew = (event == "refresh_retry").then_some(entry.next_renew);
        let failure = RefreshFailure {
            event,
            state: entry.status,
            expires_at: entry.expires_at,
            attempts: entry.renew_attempts,
            next_renew,
            retry_after_secs: next_renew.map(|t| t.saturating_sub(now)),
        };
        let notice = entry.notice(selected.source, event);
        inner.send(notice);
        Some(failure)
    }

    pub fn renewal(&self, selection: &Selection) -> Result<Value> {
        let mut inner = self.0.lock().unwrap();
        let entry = inner
            .entries
            .get_mut(&selection.source)
            .filter(|e| {
                Arc::ptr_eq(&e.gate, &selection.gate)
                    && e.revision == selection.revision
                    && e.available()
                    && e.mode == Mode::Direct
            })
            .ok_or_else(|| ApiError::bad("账号已变化或不支持本地续期"))?;
        if entry.next_renew > epoch() {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "续期任务等待重试",
            ));
        }
        entry.renew_attempts = entry.renew_attempts.saturating_add(1);
        entry.next_renew = epoch() + backoff(entry.renew_attempts);
        let request = entry.notice(selection.source, "renew");
        if entry.renew_attempts == 2 {
            let warning = entry.notice(selection.source, "renew_pending");
            inner.send(warning);
        }
        Ok(request)
    }
    pub fn take_events(&self) -> VecDeque<Value> {
        std::mem::take(&mut self.0.lock().unwrap().notices)
    }
}
