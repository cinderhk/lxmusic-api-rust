use crate::{
    accounts::{Job, LoginChange, Mode, Outcome},
    app::AppState,
    error::{ApiError, Result},
    logging::{AccountTask, RequestFields, UpstreamLog, upstream},
    login,
    model::Source,
    request_context::RequestContext,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::{MissedTickBehavior, interval};

pub(crate) mod access;
mod settings;

pub(crate) fn routes(state: &AppState) -> Router<AppState> {
    if state.config.accounts.admin_key.is_empty() {
        return Router::new();
    }
    let api = Router::new()
        .route("/admin/api/accounts", get(summary))
        .route(
            "/admin/api/accounts/kw/config",
            get(settings::get_kuwo).post(settings::update_kuwo),
        )
        .route(
            "/admin/api/settings",
            get(settings::get).post(settings::update),
        )
        .route("/admin/api/reload", post(reload))
        .route("/admin/api/restart", post(settings::restart))
        .route("/admin/api/accounts/{source}/login", post(login_action))
        .route("/admin/api/accounts/{source}/{action}", post(action))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            access::authenticate,
        ));
    Router::new()
        .merge(api)
        .route("/admin", get(access::page))
        .route("/admin/", get(access::page))
        .route("/admin/assets/{*path}", get(asset))
        .layer(middleware::map_response(protect_response))
}

// Only Vite's content-hashed files are cacheable. The entry page carries the current login lock.
async fn asset(Path(path): Path<String>) -> Result<Response> {
    static ASSETS: include_dir::Dir<'static> =
        include_dir::include_dir!("$CARGO_MANIFEST_DIR/web/dist/assets");
    let file = ASSETS
        .get_file(&path)
        .ok_or_else(|| ApiError::missing("接口不存在"))?;
    let content_type = match path.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    };
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        file.contents(),
    )
        .into_response())
}

async fn protect_response(mut response: Response) -> Response {
    let h = response.headers_mut();
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(concat!(
            "default-src 'none'; style-src 'self'; script-src 'self'; font-src 'self'; ",
            "img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        )),
    );
    response
}

async fn summary(State(state): State<AppState>) -> Json<Value> {
    state.admin_summary()
}
async fn reload(State(state): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({"changed":state.reload_accounts().await?})))
}
async fn action(
    State(state): State<AppState>,
    Path((name, action)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let source = Source::parse(&name)?;
    if !matches!(action.as_str(), "check" | "renew") || source == Source::Kw {
        RequestFields {
            platform: Some(source.as_str()),
            action: ["pause", "resume", "check", "renew"]
                .into_iter()
                .find(|&v| v == action.as_str()),
            ..Default::default()
        }
        .record();
    }
    if source == Source::Kw {
        return Err(ApiError::missing("账号操作不存在"));
    }
    let accounts = &state.providers.accounts;
    match action.as_str() {
        "pause" | "resume" => accounts.set_paused(source, action == "pause")?,
        "check" => state.account_job(source, Some(Job::Check)).await?,
        "renew" => state.account_job(source, Some(Job::Renew)).await?,
        _ => return Err(ApiError::missing("账号操作不存在")),
    }
    Ok(state.admin_summary())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    action: String,
    #[serde(default)]
    ticket: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    consent: bool,
}

async fn login_action(
    State(state): State<AppState>,
    Path(name): Path<String>,
    body: std::result::Result<Json<LoginRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Response> {
    let Json(body) = match body {
        Ok(body) => body,
        Err(err) => {
            RequestFields::rejected("json", err.status());
            return Ok(err.into_response());
        }
    };
    let source = Source::parse(&name)?;
    RequestFields {
        platform: Some(source.as_str()),
        action: ["begin", "begin_sim", "cancel", "confirm", "poll", "logout"]
            .into_iter()
            .find(|&v| v == body.action.as_str()),
        ..Default::default()
    }
    .record();
    let accounts = &state.providers.accounts;
    let selected = accounts.for_management(source)?;
    if !login::supports_login(source)
        || selected.mode == Mode::Lx
        || !selected.config.enabled(source)
    {
        return Err(ApiError::bad("此平台未启用后台登录"));
    }
    let _permit = selected
        .gate
        .try_acquire()
        .map_err(|err| ApiError::new(StatusCode::CONFLICT, "账号忙，请稍后重试").caused_by(&err))?;
    let logins = &state.logins;
    let request = async {
        match body.action.as_str() {
            "begin" if login::supports_qr(source) => logins.begin(&state.database, &selected).await,
            "begin_sim" if source == Source::Mg => {
                logins
                    .begin_sim(&state.database, &selected, body.phone.trim(), body.consent)
                    .await
            }
            "cancel" | "confirm" | "poll" => {
                let (status, login) = logins
                    .proceed(&selected, &body.ticket, &body.action)
                    .await?;
                if let Some(value) = login {
                    state
                        .save_login(&selected, Some(value), LoginChange::Manual)
                        .await?;
                }
                Ok(status)
            }
            "logout" if selected.mode == Mode::Web => {
                logins.cancel(&selected);
                state
                    .save_login(&selected, None, LoginChange::Manual)
                    .await?;
                Ok(json!({"status":"removed"}))
            }
            _ => Err(ApiError::bad("不支持的登录操作")),
        }
    };
    let data = tokio::time::timeout(Duration::from_secs(25), request)
        .await
        .unwrap_or_else(|err| Err(ApiError::timeout().caused_by(&err)))?;
    let result = data["status"].as_str().map(str::to_owned);
    let mut response = Json(data).into_response();
    if let Some(result) = result {
        response
            .extensions_mut()
            .insert(crate::logging::LoginResult(result));
    }
    Ok(response)
}

impl AppState {
    fn admin_summary(&self) -> Json<Value> {
        let mut data = self.providers.accounts.summary();
        data["systemd_managed"] = json!(crate::app::systemd_managed());
        Json(data)
    }

    async fn save_login(
        &self,
        s: &crate::accounts::Selection,
        login: Option<login::Login>,
        change: LoginChange,
    ) -> Result<()> {
        let guard = self.reload_lock.clone().lock_owned().await;
        let db = self.database.clone();
        let accounts = self.providers.accounts.clone();
        let source = s.source;
        let gate = s.gate.clone();
        tokio::task::spawn_blocking(RequestContext::wrap(move || {
            // Keep the database write and the live session swap together even if the client disconnects.
            let _guard = guard;
            let selected = accounts.for_management(source)?;
            if !Arc::ptr_eq(&selected.gate, &gate)
                || (matches!(change, LoginChange::Refreshed) && !accounts.can_refresh(&selected))
            {
                return Err(ApiError::bad("账号已更新，请重新操作"));
            }
            let checked = matches!(&login, Some(login::Login::Migu(_)));
            login::save(&db, &accounts, &selected, login, change)?;
            if checked {
                let saved = accounts.for_management(source)?;
                accounts.finish_check(&saved, Outcome::Valid, None);
            }
            Ok(())
        }))
        .await
        .map_err(crate::database::storage_error)?
    }

    pub fn start_account_tasks(self) -> Result<Self> {
        login::restore(&self.database, &self.providers.accounts)?;
        tracing::info!(
            admin_enabled = !self.config.accounts.admin_key.is_empty(),
            check_secs = self.config.accounts.check_secs,
            web_refresh_secs = self.config.accounts.web_refresh_secs,
            warning_secs = self.config.accounts.warning_secs,
            reload_secs = self.config.accounts.reload_secs,
            webhook_enabled = !self.config.accounts.webhook_url.is_empty(),
            "Account settings"
        );
        let reload_secs = self.config.accounts.reload_secs;
        if reload_secs > 0 {
            let state = self.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(reload_secs)).await;
                    RequestContext::background()
                        .scope(async {
                            if let Err(error) = state.reload_accounts().await {
                                let detail = error.detail();
                                tracing::error!(
                                    status = error.status.as_u16(),
                                    error = detail.error.as_deref(),
                                    sqlite_code = detail.sqlite_code,
                                    incomplete = detail.incomplete.then_some(true),
                                    "Account reload failed"
                                );
                            }
                        })
                        .await;
                }
            });
        }
        let state = self.clone();
        tokio::spawn(async move {
            let mut timer = interval(Duration::from_secs(2));
            timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                timer.tick().await;
                state.logins.prune();
                let jobs = state.providers.accounts.due();
                for source in jobs {
                    let _ = RequestContext::background()
                        .scope(state.account_job(source, None))
                        .await;
                }
            }
        });
        if !self.config.accounts.webhook_url.is_empty() {
            let state = self.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    for event in state.providers.accounts.take_events() {
                        RequestContext::background()
                            .scope(state.notify_webhook(&event))
                            .await;
                    }
                }
            });
        }
        Ok(self)
    }

    async fn reload_accounts(&self) -> Result<bool> {
        let db = self.database.clone();
        let _guard = self.reload_lock.lock().await;
        let accounts = &self.providers.accounts;
        let result = tokio::task::spawn_blocking(RequestContext::wrap(move || {
            db.config().map_err(|err| {
                let public = ApiError::bad("读取或校验配置失败，继续使用已有配置");
                match err.downcast::<rusqlite::Error>() {
                    Ok(sqlite) => crate::database::sqlite_error(*sqlite).for_client(public),
                    Err(err) => public.with_log(UpstreamLog::capture(err.as_ref())),
                }
            })
        }))
        .await
        .map_err(|err| {
            tracing::debug!(
                canceled = err.is_cancelled(),
                panicked = err.is_panic(),
                "Account reload worker failed"
            );
            ApiError::upstream("重载任务失败").with_log(UpstreamLog::capture(&err))
        })?
        .and_then(|cfg| accounts.reload(cfg));
        if result.is_err() {
            accounts.reload_error();
        }
        result
    }

    async fn notify_webhook(&self, event: &Value) {
        let started = Instant::now();
        if let Err(error) = self.notify(&self.config.accounts.webhook_url, event).await {
            let detail = error.detail();
            tracing::warn!(
                platform = event["source"].as_str(),
                event = event["event"].as_str(),
                operation = "webhook",
                status = error.status.as_u16(),
                upstream_status = detail.http_status(),
                error = detail.error.as_deref(),
                upstream_response = detail.response.as_deref(),
                incomplete = detail.incomplete.then_some(true),
                elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                "Account notification failed"
            );
        }
    }

    // 只发送平台与状态，不接收响应中的新凭据。授权服务负责更新本地配置。
    async fn notify(&self, url: &str, event: &Value) -> Result<()> {
        let started = Instant::now();
        let result = self.providers.control.post(url).json(event).send().await;
        let success = result.as_ref().is_ok_and(|r| r.status().is_success());
        tracing::debug!(
            platform = event["source"].as_str(),
            event = event["event"].as_str(),
            upstream_status = result.as_ref().ok().map(|r| r.status().as_u16()),
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            success,
            "Account notification"
        );
        let failed = || ApiError::upstream("账号服务未接受通知");
        let response = result.map_err(|e| failed().with_log(UpstreamLog::network(&e)))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(failed().with_log(upstream::failure(response).await))
        }
    }

    async fn account_job(&self, source: Source, manual: Option<Job>) -> Result<()> {
        let mut task = AccountTask::new(manual.as_ref());
        let automatic = manual.is_none();
        let action = task.operation;
        let result = self.run_account_job(source, manual, &mut task).await;
        if automatic {
            if let Err(error) = &result {
                task.failed(source, automatic, error);
            }
        } else {
            RequestFields {
                platform: Some(source.as_str()),
                action: Some(action),
                phase: result.is_err().then_some(task.phase),
                ..Default::default()
            }
            .record();
        }
        result
    }

    async fn run_account_job(
        &self,
        source: Source,
        manual: Option<Job>,
        task: &mut AccountTask,
    ) -> Result<()> {
        let accounts = &self.providers.accounts;
        let selected = accounts.for_management(source)?;
        task.mode = Some(selected.mode);
        if !selected.config.enabled(source) {
            return Err(ApiError::bad("平台未启用"));
        }
        let automatic = manual.is_none();
        task.phase = "acquire";
        let _gate = match selected.gate.try_acquire() {
            Ok(permit) => permit,
            Err(_) if automatic => return Ok(()),
            Err(err) => {
                return Err(
                    ApiError::new(StatusCode::CONFLICT, "此账号正在检查或续期").caused_by(&err)
                );
            }
        };
        if automatic && self.logins.pending(source) {
            return Ok(());
        }
        let settings = &self.config.accounts;
        let Some(job) = manual.or_else(|| accounts.scheduled_job(&selected)) else {
            return Ok(());
        };
        task.operation = match job {
            Job::Check => "check",
            Job::Renew if selected.mode == Mode::Web => "refresh",
            Job::Renew => "renew",
        };
        task.phase = "validate";
        if selected.paused {
            return Err(ApiError::bad("账号已暂停"));
        }
        let started = Instant::now();
        if matches!(job, Job::Renew) && selected.mode == Mode::Web {
            if !accounts.can_refresh(&selected) {
                return Err(ApiError::bad("平台要求验证，请在官方客户端完成验证"));
            }
            let current = selected
                .login
                .as_ref()
                .ok_or_else(|| ApiError::bad("请先扫码登录"))?;
            let result = async {
                task.phase = "sdk";
                let login = tokio::time::timeout(Duration::from_secs(25), current.refresh())
                    .await
                    .map_err(|err| ApiError::timeout().caused_by(&err))??;
                task.phase = "save_login";
                self.save_login(&selected, Some(login), LoginChange::Refreshed)
                    .await
            }
            .await;
            if let Err(error) = &result {
                task.refresh = accounts.refresh_failed(&selected, error.account_issue, automatic);
            }
            tracing::debug!(
                platform = source.as_str(),
                automatic,
                success = result.is_ok(),
                elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                "Account refresh"
            );
            return result;
        } else if matches!(job, Job::Renew) {
            if settings.renew_url.is_empty() {
                return Err(ApiError::bad("未配置授权续期服务"));
            }
            let event = accounts.renewal(&selected)?;
            task.phase = "notify";
            self.notify(&settings.renew_url, &event).await?;
            task.phase = "reload";
            let changed = self.reload_accounts().await?;
            tracing::debug!(
                platform = source.as_str(),
                automatic,
                changed,
                elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                "Renewal requested"
            );
        } else {
            if selected.expired {
                return Err(ApiError::bad("已到期，请刷新或重新登录"));
            }
            if !matches!(selected.mode, Mode::Direct | Mode::Web)
                || !login::supports_check(source, selected.mode)
            {
                return Err(ApiError::bad("此账号不支持登录检查"));
            }
            let _permit = self.permits.try_acquire().map_err(|err| {
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "服务繁忙").caused_by(&err)
            })?;
            let mut details = crate::logging::CheckDetails::default();
            let (result, updated) = tokio::time::timeout(
                Duration::from_secs(self.config.server.timeout_secs),
                async {
                    if let Some(login::Login::Migu(account)) = selected.login.as_deref() {
                        account.check(&self.providers.control, &mut details).await
                    } else {
                        (
                            self.providers.check_login(&selected, &mut details).await,
                            None,
                        )
                    }
                },
            )
            .await
            .unwrap_or_else(|err| {
                details.upstream = UpstreamLog::capture(&err);
                (Outcome::TemporaryFailure, None)
            });
            details.retry_after_secs = details.retry_after_secs.filter(|_| settings.check_secs > 0);
            details.record(source, automatic, result, started);
            if let Some(new) = updated {
                task.phase = "save_login";
                let saved = self
                    .save_login(
                        &selected,
                        Some(login::Login::Migu(new)),
                        LoginChange::Manual,
                    )
                    .await;
                if saved.is_err() {
                    accounts.finish_check(&selected, Outcome::TemporaryFailure, None);
                }
                return saved;
            }
            accounts.finish_check(&selected, result, details.retry_after_secs);
        }
        Ok(())
    }
}
