use super::{Providers, UpstreamJson, epoch};
use crate::{
    accounts::Outcome,
    error::{ApiError, Result},
    logging::{CheckDetails, UpstreamLog, upstream},
    model::{MusicUrl, Quality, Source},
};
use reqwest::{RequestBuilder, StatusCode};
use serde_json::Value;

// 仅检查携带当前账号的请求。不能把曲目无权、VIP 到期或普通 403 当成掉线。
fn account_issue(source: Source, body: &Value) -> Option<Outcome> {
    let mut expired = false;
    for field in [
        "code",
        "status_code",
        "error_code",
        "returnCode",
        "error",
        "errorCode",
    ] {
        let Some(value) = body.get(field) else {
            continue;
        };
        if let Some(code) = value.as_u64() {
            expired |= code == 401 || (source == Source::Wy && code == 301);
            continue;
        }
        match value.as_str().unwrap_or_default() {
            "401"
            | "LOGIN_EXPIRED"
            | "TOKEN_EXPIRED"
            | "SESSION_EXPIRED"
            | "MUSIC_ACCOUNT_INVALID"
            | "NOT_LOGIN" => expired = true,
            "301" if source == Source::Wy => expired = true,
            "VERIFICATION_REQUIRED" | "MUSIC_VERIFICATION_REQUIRED" | "CAPTCHA_REQUIRED" => {
                return Some(Outcome::VerificationRequired);
            }
            _ => {}
        }
    }
    expired.then_some(Outcome::Expired)
}

impl Providers {
    pub(super) async fn account_json(&self, request: RequestBuilder) -> Result<UpstreamJson> {
        self.classify_account_response(self.json(request).await, "request")
    }

    fn classify_account_response(
        &self,
        result: Result<UpstreamJson>,
        request_key: &str,
    ) -> Result<UpstreamJson> {
        let Some(source) = self.selected else {
            return result;
        };
        let issue = match &result {
            Ok(body) => {
                account_issue(source, body).or_else(|| account_issue(source, &body[request_key]))
            }
            Err(e)
                if e.detail()
                    .status
                    .is_some_and(|s| s.is_client_error() && s != StatusCode::TOO_MANY_REQUESTS) =>
            {
                serde_json::from_str(&e.message)
                    .ok()
                    .and_then(|v| account_issue(source, &v))
                    .or_else(|| {
                        (e.detail().status == Some(StatusCode::UNAUTHORIZED))
                            .then_some(Outcome::Expired)
                    })
            }
            _ => None,
        };
        if let Some(issue) = issue {
            let mut err = ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                if issue == Outcome::Expired {
                    "平台登录已失效，请重新授权"
                } else {
                    "平台要求验证，请在官方客户端完成验证"
                },
            );
            err.account_issue = Some(issue);
            return Err(match result {
                Err(upstream) => upstream.for_client(err),
                Ok(body) => err.with_log(body.detail()),
            });
        }
        result
    }

    // 由自建 LX API Server 保管平台登录态。只发送服务级鉴权头，禁止跟随重定向。
    pub(super) async fn lx_url(
        &self,
        source: Source,
        id: &str,
        quality: Quality,
    ) -> Result<MusicUrl> {
        let lx = self
            .config
            .accounts
            .lx
            .as_ref()
            .ok_or_else(|| ApiError::upstream("缺少托管配置"))?;
        let mid;
        let id = if source == Source::Tx && id.bytes().all(|b| b.is_ascii_digit()) {
            let track = self.tx_track(id).await?;
            mid = track["mid"]
                .as_str()
                .filter(|s| source.validate_id(s).is_ok())
                .ok_or_else(|| track.attach(ApiError::missing("缺少 songmid")))?
                .to_owned();
            &mid
        } else {
            id
        };
        let target = format!(
            "{}/url/{}/{}/{}",
            lx.base_url.trim_end_matches('/'),
            source.as_str(),
            id,
            quality.as_str()
        );
        let response = upstream::fetch_response(
            self.control
                .get(target)
                .header("X-Request-User", &lx.user)
                .header("X-Request-Key", &lx.key),
            self.config.server.max_response_bytes,
            upstream::Kind::Private,
        )
        .await
        .map_err(|err| err.for_client(ApiError::upstream("托管服务请求失败")))?;
        let body = UpstreamJson::parse(response)
            .map_err(|err| err.for_client(ApiError::upstream("无效的托管服务响应")))?;
        let code = body["code"].as_i64();
        let failure = |public: ApiError| {
            let mut detail = body.detail();
            detail.error = public.detail().error;
            detail.code = UpstreamLog::code_value(&body["code"]);
            public.with_log(detail)
        };
        match code {
            Some(0) => {}
            Some(2) => return Err(failure(ApiError::missing("托管平台无法提供该歌曲或音质"))),
            Some(5) => {
                return Err(failure(ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "托管服务请求过多",
                )));
            }
            _ => {
                return Err(failure(ApiError::upstream(
                    "托管服务拒绝请求，请检查服务状态和授权",
                )));
            }
        }
        let extra = &body["extra"];
        if extra["expire"]["canExpire"] == true
            && extra["expire"]["time"]
                .as_u64()
                .is_some_and(|ts| ts <= epoch())
        {
            return Err(failure(ApiError::upstream("托管服务返回了过期链接")));
        }
        if let Some(actual) = extra["quality"]["result"].as_str()
            && Quality::parse(actual).ok() != Some(quality)
        {
            return Err(failure(ApiError::missing("托管平台返回音质不符")));
        }
        MusicUrl::new(
            body["data"]
                .as_str()
                .ok_or_else(|| failure(ApiError::missing("托管服务未返回播放链接")))?,
            quality,
        )
        .map_err(failure)
    }
}

fn tx_login_outcome(body: &Value, expected_uin: &str, details: &mut CheckDetails) -> Outcome {
    let request = &body["req_0"];
    let data = &request["data"];
    // The gateway and the individual RPC can succeed or fail independently.
    for code in [&body["code"], &request["code"]]
        .into_iter()
        .chain(data.get("code"))
    {
        match code.as_i64() {
            Some(0) => {}
            Some(1000 | 104400 | 104401) => {
                return Outcome::Expired;
            }
            Some(500003 | 500020) => {
                details.retry_after_secs = Some(120);
                return Outcome::TemporaryFailure;
            }
            _ => return Outcome::Unknown,
        }
    }

    let Some(info) = ["info", "userInfo", "user"]
        .into_iter()
        .find_map(|key| data[key].as_object().filter(|v| !v.is_empty()))
    else {
        return Outcome::Unknown;
    };
    // GetLoginUserInfo may return a profile without a UIN. Never ignore a conflicting ID.
    if let Some(id) = info.get("uin") {
        let uin = crate::model::string(id);
        if uin.trim().is_empty() || uin == "0" {
            return Outcome::Unknown;
        }
        let matches = uin == expected_uin;
        details.uin_matches = Some(matches);
        if !matches {
            return Outcome::Unknown;
        }
        return Outcome::Valid;
    }
    if ["nick", "nickname", "logo"]
        .into_iter()
        .filter_map(|key| info.get(key).and_then(Value::as_str))
        .any(|v| !v.trim().is_empty())
    {
        return Outcome::Valid;
    }
    Outcome::Unknown
}

// 只访问当前登录账号的资料接口，不依赖公开曲目、VIP 或播放权限。
impl Providers {
    pub(crate) async fn check_login(
        &self,
        s: &crate::accounts::Selection,
        details: &mut CheckDetails,
    ) -> Outcome {
        if s.source == Source::Kg {
            return crate::login::check_kg(s, details).await;
        }
        let scoped = self.with_selection(s);
        let cfg = &s.config;
        let request = match s.source {
            Source::Wy => self
                .control
                .get("https://music.163.com/api/nuser/account/get")
                .header("Cookie", format!("MUSIC_U={}", cfg.wy.music_u))
                .header("Referer", "https://music.163.com/"),
            Source::Qishui => self
                .control
                .get("https://api.qishui.com/luna/pc/me")
                .query(&[
                    ("aid", "386088"),
                    ("app_name", "luna_pc"),
                    ("device_platform", "windows"),
                    ("device_id", cfg.qishui.device_id.as_str()),
                    ("iid", cfg.qishui.install_id.as_str()),
                ])
                .header("Cookie", &cfg.qishui.cookie)
                .header("Referer", "https://music.douyin.com/"),
            Source::Tx => {
                let body = serde_json::json!({
                    "comm": scoped.tx_comm(Some(&cfg.tx)),
                    "req_0": {
                        "module": "music.UserInfo.userInfoServer",
                        "method": "GetLoginUserInfo",
                        "param": {}
                    }
                })
                .to_string();
                self.control
                    .post("https://u.y.qq.com/cgi-bin/musics.fcg")
                    .query(&[("sign", crate::crypto::tencent_sign(&body))])
                    .header("Content-Type", "application/json")
                    .body(body)
            }
            _ => return Outcome::Unknown,
        };
        let response = scoped.json(request).await;
        let request_key = if s.source == Source::Tx {
            "req_0"
        } else {
            "request"
        };
        // Retain the codes before applying the account state transition.
        match &response {
            Ok(body) => {
                details.upstream.status = Some(body.status);
                details.upstream.code = UpstreamLog::code_value(&body["code"])
                    .or_else(|| UpstreamLog::code_value(&body["status_code"]));
                let request = &body[request_key];
                details.request_code = request["code"].as_i64();
                details.request_subcode = request["subcode"].as_i64();
            }
            Err(e) => details.upstream = e.detail(),
        }
        let b = match scoped.classify_account_response(response, request_key) {
            Ok(b) => b,
            Err(e) => {
                let log = e.detail();
                details.upstream = UpstreamLog {
                    code: details.upstream.code.take().or(log.code),
                    ..log
                };
                return e.account_issue.unwrap_or(Outcome::TemporaryFailure);
            }
        };
        fn identified(id: &Value) -> bool {
            id.as_u64().is_some_and(|v| v != 0)
                || id
                    .as_str()
                    .is_some_and(|v| !v.trim().is_empty() && v != "0")
        }
        let outcome = match s.source {
            Source::Wy
                if b["code"] == 200
                    && (identified(&b["account"]["id"]) || identified(&b["profile"]["userId"])) =>
            {
                Outcome::Valid
            }
            Source::Wy
                if b["code"] == 200
                    && b.get("account") == Some(&Value::Null)
                    && b["profile"].is_null() =>
            {
                Outcome::Expired
            }
            Source::Tx => tx_login_outcome(&b, &cfg.tx.uin, details),
            Source::Qishui if b["status_code"] == 1000016 => Outcome::Expired,
            Source::Qishui if b["status_code"] == 0 || b["code"] == 0 => {
                let valid = [&b["data"], &*b].iter().any(|root| {
                    ["my_info", "myInfo", "user", "user_info", "account", "me"]
                        .iter()
                        .any(|k| {
                            ["id", "user_id", "uid"]
                                .iter()
                                .any(|f| identified(&root[*k][*f]))
                        })
                });
                if valid {
                    Outcome::Valid
                } else {
                    Outcome::Unknown
                }
            }
            _ => Outcome::Unknown,
        };
        if outcome != Outcome::Valid {
            details.upstream = UpstreamLog {
                code: details.upstream.code.take(),
                ..b.detail()
            };
        }
        outcome
    }
}
