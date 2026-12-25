//! An admin starts a fresh login with the music service. Both the phone's
//! approval and a separate confirmation in the admin page are required.
use super::{Selection, service_error};
use crate::{
    config::Qishui,
    database::Database,
    error::{ApiError, Result},
    logging::{UpstreamLog, upstream},
    model::Source,
    providers::UpstreamJson,
};
use reqwest::{
    Client, StatusCode, Url,
    cookie::{CookieStore, Jar},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const API: &str = "https://api.qishui.com";
const PROFILE: &str = "https://api.qishui.com/luna/pc/me";

#[derive(Serialize, Deserialize, Clone)]
struct Device {
    device_id: String,
    install_id: String,
}

impl Device {
    async fn load(db: &Database, selected: &Selection) -> Result<Self> {
        if let Some(super::Login::Qishui(previous)) = selected.login.as_deref() {
            return Ok(previous.device.clone());
        }
        let cfg = &selected.config.qishui;
        db.device(Source::Qishui, || {
            let generate = |base: u64| -> Result<String> {
                let mut raw = [0; 8];
                getrandom::getrandom(&mut raw)
                    .map_err(|err| service_error().with_log(UpstreamLog::text(&err.to_string())))?;
                Ok((base + u64::from_le_bytes(raw) % (9 * base)).to_string())
            };
            let device = Self {
                device_id: if cfg.device_id.is_empty() {
                    generate(1_000_000_000_000_000)?
                } else {
                    cfg.device_id.clone()
                },
                install_id: if cfg.install_id.is_empty() {
                    generate(100_000_000_000_000)?
                } else {
                    cfg.install_id.clone()
                },
            };
            Ok(device)
        })
        .await
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Account {
    device: Device,
    cookie: String,
}

impl Account {
    pub(super) fn apply(&self, cfg: &mut Qishui) -> Result<()> {
        if !self
            .cookie
            .split(';')
            .filter_map(|v| v.trim().split_once('='))
            .any(|(k, v)| {
                matches!(k, "sessionid" | "sessionid_ss" | "sid_tt" | "sid_guard")
                    && !v.is_empty()
                    && v != "deleted"
            })
            || reqwest::header::HeaderValue::from_str(&self.cookie).is_err()
        {
            return Err(ApiError::upstream("汽水未返回可用的登录信息，请重新扫码"));
        }
        cfg.cookie.clone_from(&self.cookie);
        cfg.device_id.clone_from(&self.device.device_id);
        cfg.install_id.clone_from(&self.device.install_id);
        cfg.expires_at = 0;
        Ok(())
    }
}

pub(super) struct Session {
    device: Device,
    client: Client,
    jar: Arc<Jar>,
    token: String,
}

pub(super) enum Progress {
    Waiting,
    Scanned,
    SlowDown,
    Confirmed(Account),
    Expired,
}

fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

fn network(err: ApiError) -> ApiError {
    let public = if err.detail().status == Some(StatusCode::TOO_MANY_REQUESTS) {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "汽水请求过于频繁，请稍后重试",
        )
    } else {
        service_error()
    };
    err.for_client(public)
}

fn check_response(reply: &UpstreamJson) -> Result<()> {
    let code = number(&reply["data"]["error_code"]).or_else(|| number(&reply["error_code"]));
    match code {
        Some(4031) => Err(ApiError::upstream(
            "汽水暂不接受当前登录接口版本（4031），请更新服务。原登录已保留",
        )),
        Some(2046) => Err(ApiError::upstream(
            "汽水要求额外身份验证。请在官方客户端完成验证后重新扫码，本次登录未保存",
        )),
        Some(7) => Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "汽水请求过于频繁，请稍后重试",
        )),
        Some(0) | None if reply["message"] != "error" => Ok(()),
        _ => Err(ApiError::upstream("汽水未接受本次登录，请稍后重试")),
    }
    .map_err(|err| {
        err.with_log(UpstreamLog {
            code: UpstreamLog::code_value(&reply["data"]["error_code"])
                .or_else(|| UpstreamLog::code_value(&reply["error_code"])),
            ..reply.detail()
        })
    })
}

impl Session {
    pub(super) async fn begin(db: &Database, selected: &Selection) -> Result<(Self, String)> {
        let device = Device::load(db, selected).await?;
        // Never seed a new attempt with an old account. The jar belongs to this ticket.
        let jar = Arc::new(Jar::default());
        let client = Client::builder()
            .cookie_provider(jar.clone())
            .user_agent(format!(
                "{} (compatible; SodaMusic/3.2.1)",
                crate::USER_AGENT
            ))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|err| service_error().caused_by(&err))?;
        let mut session = Self {
            device,
            client,
            jar,
            token: String::new(),
        };
        let reply = session.request().await?;
        check_response(&reply)?;
        let data = &reply["data"];
        session.token = data["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.len() <= 2048)
            .ok_or_else(|| reply.attach(ApiError::upstream("汽水未返回扫码票据")))?
            .to_owned();
        let link = data["qrcode_index_url"].as_str().unwrap_or_default();
        let url = Url::parse(link).map_err(|err| reply.attach(service_error().caused_by(&err)))?;
        if !official(&url)
            || !url
                .query_pairs()
                .any(|(k, v)| k == "token" && v == session.token)
        {
            return Err(reply.attach(ApiError::upstream("汽水返回的二维码地址与本次登录不匹配")));
        }
        Ok((session, link.into()))
    }

    async fn request(&self) -> Result<UpstreamJson> {
        let mut form = vec![
            ("next", API),
            ("need_logo", "false"),
            ("need_short_url", "false"),
        ];
        let request = if self.token.is_empty() {
            self.client
                .get(format!("{API}/passport/web/get_qrcode/"))
                .query(&form)
        } else {
            form.extend([
                ("is_frontier", "true"),
                ("is_new_login", "1"),
                ("token", self.token.as_str()),
            ]);
            let body = serde_urlencoded::to_string(&form)
                .map_err(|err| service_error().caused_by(&err))?;
            self.client
                .post(format!("{API}/passport/web/check_qrconnect/"))
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header(
                    "x-ss-stub",
                    crate::crypto::md5_hex(&body).to_ascii_uppercase(),
                )
                .body(body)
        };
        let device = &self.device;
        let req = request
            .query(&[
                ("aid", "386088"),
                ("language", "zh"),
                ("account_sdk_source", "web"),
                ("device_platform", "PC"),
                ("version_code", "3.5.2"),
                ("passport_jssdk_version", "2.4.13"),
                ("passport_jssdk_type", "normal"),
                ("is_from_ttaccountsdk", "1"),
                ("is_from_iesaccountsaas", "1"),
                ("request_host", "app%3A%2F%2Fresources"),
                ("p_js_v", "2.4.13"),
                ("p_js_t", "pro"),
                ("p_zt", "3.3.5"),
                ("p_ver", "1.0.29"),
                ("p_bd", "1.0.0.41"),
                ("account_sdk_source_info", "00"),
                ("is_new_login", "1"),
                ("device_id", &device.device_id),
                ("install_id", &device.install_id),
                ("did", &device.device_id),
                ("iid", &device.install_id),
            ])
            .header("Accept", "application/json");
        let response = upstream::fetch_response(req, 256 * 1024, upstream::Kind::Login)
            .await
            .map_err(network)?;
        UpstreamJson::parse(response)
            .map_err(|err| err.for_client(ApiError::upstream("汽水登录响应格式异常")))
    }

    pub(super) async fn poll(&mut self) -> Result<Progress> {
        let reply = match self.request().await {
            Err(e) if e.status == StatusCode::TOO_MANY_REQUESTS => {
                e.detail().warn("qishui", "poll");
                return Ok(Progress::SlowDown);
            }
            result => result?,
        };
        let data = &reply["data"];
        if number(&data["error_code"]).or_else(|| number(&reply["error_code"])) == Some(2) {
            return Ok(Progress::Expired);
        }
        if let Err(e) = check_response(&reply) {
            return if e.status == StatusCode::TOO_MANY_REQUESTS {
                e.detail().warn("qishui", "poll");
                Ok(Progress::SlowDown)
            } else {
                Err(e)
            };
        }
        let status = &data["status"];
        match (status.as_str(), number(status)) {
            (Some("expired" | "canceled" | "cancelled"), _) => return Ok(Progress::Expired),
            (Some("scanned"), _) | (_, Some(2)) => return Ok(Progress::Scanned),
            (Some("new" | "waiting"), _) | (_, Some(0 | 1)) => return Ok(Progress::Waiting),
            (Some("confirmed" | "success"), _) | (_, Some(3)) => {}
            _ if data["logged_in"] == true => {}
            _ => return Err(reply.attach(ApiError::upstream("汽水未确认当前扫码状态，请重新扫码"))),
        }
        // Complete at most one same-service redirect. Never pass the jar to another host.
        if let Some(raw) = data["redirect_url"].as_str().filter(|v| !v.is_empty()) {
            let url =
                Url::parse(raw).map_err(|err| reply.attach(service_error().caused_by(&err)))?;
            if !official(&url) || url.host_str() != Some("api.qishui.com") {
                return Err(reply.attach(ApiError::upstream("汽水登录回调地址无效")));
            }
            let started = Instant::now();
            let res = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|e| service_error().with_log(UpstreamLog::network(&e)))?;
            let status = res.status();
            if !status.is_success() && !status.is_redirection() {
                return Err(service_error().with_log(upstream::failure(res).await));
            }
            upstream::debug_unread(res, reqwest::Method::GET, started);
        }
        let profile = Url::parse(PROFILE).map_err(|err| service_error().caused_by(&err))?;
        let cookie = self
            .jar
            .cookies(&profile)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .ok_or_else(|| reply.attach(ApiError::upstream("汽水未返回登录信息，请重新扫码")))?;
        let account = Account {
            device: self.device.clone(),
            cookie,
        };
        account
            .apply(&mut Qishui::default())
            .map_err(|err| reply.attach(err))?;
        Ok(Progress::Confirmed(account))
    }
}

fn official(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.host_str(), Some("bff-pc.qishui.com" | "api.qishui.com"))
}
