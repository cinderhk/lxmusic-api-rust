//! Administrator-initiated China Mobile SIM sign-in. Approval happens on the
//! subscriber's phone. Only a validated music login can be saved by the admin.
use crate::{
    accounts::Outcome,
    config::Migu,
    database::Database,
    error::{ApiError, Result},
    logging::{
        CheckDetails,
        upstream::{self, Kind, ReadError},
    },
    model::Source,
};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, header::HeaderValue};
use rsa::{BigUint, Pkcs1v15Encrypt, RsaPublicKey, rand_core::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

const KEY: &str = "https://passport.migu.cn/password/publickey";
const SEND: &str = "https://passport.migu.cn/api/simauth/send";
const QUERY: &str = "https://passport.migu.cn/api/simauth/query";
const AUTHORIZE: &str = "https://c.musicapp.migu.cn/user/h5/token-validate/v3.0";
const CHECK: &str = "https://c.musicapp.migu.cn/mgateway/api/checkPacMtoken";
const MUSIC_SITE: &str = "220029";
const RESPONSE_LIMIT: usize = 65_536;

#[derive(Serialize, Deserialize)]
pub(crate) struct Account {
    music_session: String,
}

pub(super) struct Pending {
    client: Client,
    request_id: String,
}

fn invalid() -> ApiError {
    ApiError::upstream("咪咕未返回有效登录结果，原账号已保留")
}

fn network(err: reqwest::Error) -> ApiError {
    // The one-use authorization URL and the response can contain private data.
    if err.is_timeout() {
        ApiError::timeout()
    } else {
        ApiError::upstream("无法连接咪咕登录服务，请稍后再试")
    }
}

async fn post_json(request: RequestBuilder) -> Result<Value> {
    let started = Instant::now();
    let response = request.send().await.map_err(network)?;
    json(response, Method::POST, started).await
}

async fn json(mut response: Response, method: Method, started: Instant) -> Result<Value> {
    let status = response.status();
    if !status.is_success() {
        upstream::debug_unread(response, method, Kind::Login, RESPONSE_LIMIT, started);
        return Err(if status == StatusCode::TOO_MANY_REQUESTS {
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "咪咕登录请求过于频繁，请稍后再试",
            )
        } else {
            invalid()
        });
    }
    let mut bytes = Vec::new();
    upstream::read_body(
        &mut response,
        &mut bytes,
        RESPONSE_LIMIT,
        &method,
        Kind::Login,
        started,
    )
    .await
    .map_err(|error| match error {
        ReadError::Network(err) => network(err),
        ReadError::Limit => invalid(),
    })?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

fn status(reply: &Value) -> Option<u64> {
    let v = &reply["status"];
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

async fn installation_id(db: &Database) -> Result<String> {
    let id = db
        .device(Source::Mg, || Ok(uuid::Uuid::now_v7().simple().to_string()))
        .await?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(super::storage_error(()));
    }
    Ok(id)
}

async fn encrypt_number(client: &Client, phone: &str) -> Result<String> {
    let reply = post_json(client.post(KEY)).await?;
    if status(&reply) != Some(2000) {
        return Err(invalid());
    }
    let component = |name: &str| {
        let text = reply["result"][name]
            .as_str()
            .filter(|s| s.len() <= 1026)
            .ok_or_else(invalid)?;
        BigUint::parse_bytes(text.as_bytes(), 16).ok_or_else(invalid)
    };
    let key = RsaPublicKey::new(component("modulus")?, component("publicExponent")?)
        .map_err(|_| invalid())?;
    let encrypted = key
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, phone.as_bytes())
        .map_err(|_| invalid())?;
    Ok(hex::encode(encrypted))
}

impl Pending {
    pub(super) async fn begin(db: &Database, phone: &str) -> Result<Self> {
        let client = Client::builder()
            .user_agent(crate::USER_AGENT)
            .cookie_store(true)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(network)?;
        let device = installation_id(db).await?;
        let encrypted = encrypt_number(&client, phone).await?;
        let reply = post_json(client.post(SEND).form(&[
            ("isAsync", "true"),
            ("sim", "1"),
            ("appType", "0"),
            ("relayState", ""),
            ("sourceID", MUSIC_SITE),
            ("encMsisdn", &encrypted),
            ("fingerPrint", &device),
            ("fingerPrintDetail", &device),
        ]))
        .await?;
        if status(&reply) != Some(2000) {
            return Err(ApiError::upstream(
                "咪咕未受理登录，请确认本人号码支持中国移动 SIM 登录，稍后再试",
            ));
        }
        let request_id = reply["result"]["sim_sessionid"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 1024)
            .ok_or_else(invalid)?
            .to_owned();
        Ok(Self { client, request_id })
    }

    pub(super) async fn poll(&self) -> Result<Option<Account>> {
        let reply = post_json(self.client.post(QUERY).form(&[
            ("isAsync", "true"),
            ("sim_sessionid", self.request_id.as_str()),
            ("sourceID", MUSIC_SITE),
        ]))
        .await?;
        match status(&reply) {
            Some(4071) => return Ok(None),
            Some(2000) => {}
            _ => {
                return Err(ApiError::upstream(
                    "咪咕未确认登录，可能已取消或超时。原账号已保留",
                ));
            }
        }
        let ticket = reply["result"]["token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            .ok_or_else(invalid)?;
        let started = Instant::now();
        let response = self
            .client
            .get(AUTHORIZE)
            .query(&[
                ("token", ticket),
                ("type", "2"),
                ("sourceId", MUSIC_SITE),
                ("activityId", "MUSIC-WWW"),
            ])
            .send()
            .await
            .map_err(network)?;
        let status = response.status();
        let music_session = response
            .cookies()
            .find(|c| c.name() == "pacmtoken")
            .map(|c| c.value().to_owned());
        upstream::debug_unread(response, Method::GET, Kind::Login, RESPONSE_LIMIT, started);
        if !status.is_success() {
            return Err(invalid());
        }
        let account = Account {
            music_session: music_session.ok_or_else(invalid)?,
        };
        // Do not use the passport cookie jar to validate the new music login.
        let verifier = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(network)?;
        let mut details = CheckDetails::default();
        match account.check(&verifier, &mut details).await {
            (Outcome::Valid, updated) => Ok(Some(updated.unwrap_or(account))),
            _ => {
                tracing::debug!(
                    platform = "mg",
                    upstream_status = details.upstream_status,
                    code = details.code,
                    local_reason = details.reason,
                    "SIM login verification failed"
                );
                Err(ApiError::upstream(
                    "手机已确认，咪咕音乐未能验证登录，原账号已保留",
                ))
            }
        }
    }
}

impl Account {
    fn header(&self) -> Result<HeaderValue> {
        let raw = &self.music_session;
        if raw.is_empty()
            || raw.len() > 8192
            || raw == "deleted"
            || !raw.bytes().all(|c| c.is_ascii_graphic() && c != b';')
        {
            return Err(invalid());
        }
        let mut value = HeaderValue::from_str(raw).map_err(|_| invalid())?;
        value.set_sensitive(true);
        Ok(value)
    }

    pub(super) fn apply(&self, cfg: &mut Migu) -> Result<()> {
        cfg.web_session = Some(self.header()?);
        cfg.token.clear();
        cfg.uid.clear();
        cfg.expires_at = 0;
        Ok(())
    }

    pub(crate) async fn check(
        &self,
        client: &Client,
        details: &mut CheckDetails,
    ) -> (Outcome, Option<Self>) {
        let Ok(value) = self.header() else {
            details.reason = Some("invalid_session_header");
            return (Outcome::Unknown, None);
        };
        let started = Instant::now();
        let res = match client.get(CHECK).header("pacmtoken", value).send().await {
            Ok(res) => res,
            Err(err) => {
                details.reason = Some(if err.is_timeout() {
                    "timeout"
                } else {
                    "network_error"
                });
                return (Outcome::TemporaryFailure, None);
            }
        };
        details.upstream_status = Some(res.status().as_u16());
        if res.status() == StatusCode::UNAUTHORIZED {
            upstream::debug_unread(res, Method::GET, Kind::Login, RESPONSE_LIMIT, started);
            details.reason = Some("login_expired");
            return (Outcome::Expired, None);
        }
        let replacement = res
            .headers()
            .get("pacmtoken")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_owned())
            .or_else(|| {
                res.cookies()
                    .find(|c| c.name() == "pacmtoken")
                    .map(|c| c.value().to_owned())
            });
        let Ok(data) = json(res, Method::GET, started).await else {
            details.reason = Some("invalid_response");
            return (Outcome::TemporaryFailure, None);
        };
        let code = data.get("returnCode").or_else(|| data.get("code"));
        let code = code.and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        });
        details.code = code.as_deref().and_then(|s| s.parse().ok());
        match code.as_deref() {
            Some("000000" | "0000" | "0") if data["success"] != false => {
                let updated = replacement
                    .filter(|v| v != &self.music_session)
                    .map(|music_session| Self { music_session })
                    .filter(|a| a.header().is_ok());
                (Outcome::Valid, updated)
            }
            Some("850001" | "850005") => (Outcome::Expired, None),
            Some("850002" | "850003") => (Outcome::TemporaryFailure, None),
            _ => {
                details.reason = Some("unrecognized_account_response");
                (Outcome::Unknown, None)
            }
        }
    }
}
