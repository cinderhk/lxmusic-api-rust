//! Administrator-initiated China Mobile SIM sign-in. Approval happens on the
//! subscriber's phone. Only a validated music login can be saved by the admin.
use crate::{
    accounts::Outcome,
    config::Migu,
    database::Database,
    error::{ApiError, Result},
    logging::{
        CheckDetails, UpstreamLog,
        upstream::{self, Kind, ReadError},
    },
    model::Source,
    providers::UpstreamJson,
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
    let public = if err.is_timeout() {
        ApiError::timeout()
    } else {
        ApiError::upstream("无法连接咪咕登录服务，请稍后再试")
    };
    public.with_log(UpstreamLog::network(&err))
}

async fn post_json(request: RequestBuilder) -> Result<UpstreamJson> {
    let started = Instant::now();
    let response = request.send().await.map_err(network)?;
    json(response, Method::POST, started).await
}

async fn json(mut response: Response, method: Method, started: Instant) -> Result<UpstreamJson> {
    let status = response.status();
    if !status.is_success() {
        return Err(if status == StatusCode::TOO_MANY_REQUESTS {
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "咪咕登录请求过于频繁，请稍后再试",
            )
        } else {
            invalid()
        }
        .with_log(upstream::failure(response).await));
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
        ReadError::Network(err) => {
            let error = network(err);
            let detail = UpstreamLog {
                status: Some(status),
                incomplete: true,
                ..error.detail()
            };
            error.with_log(detail)
        }
        ReadError::Limit => invalid().with_log(UpstreamLog {
            incomplete: true,
            ..UpstreamLog::http(status)
        }),
    })?;
    UpstreamJson::parse(upstream::HttpBody { status, bytes })
        .map_err(|err| err.for_client(invalid()))
}

fn status(reply: &Value) -> Option<u64> {
    let v = &reply["status"];
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn reply_log(reply: &UpstreamJson) -> UpstreamLog {
    UpstreamLog {
        code: UpstreamLog::code_value(&reply["status"]),
        ..reply.detail()
    }
}

async fn installation_id(db: &Database) -> Result<String> {
    let id = db
        .device(Source::Mg, || Ok(uuid::Uuid::now_v7().simple().to_string()))
        .await?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(crate::database::storage_unavailable());
    }
    Ok(id)
}

async fn encrypt_number(client: &Client, phone: &str) -> Result<String> {
    let reply = post_json(client.post(KEY)).await?;
    if status(&reply) != Some(2000) {
        return Err(invalid().with_log(reply_log(&reply)));
    }
    let component = |name: &str| {
        let text = reply["result"][name]
            .as_str()
            .filter(|s| s.len() <= 1026)
            .ok_or_else(|| invalid().with_log(reply_log(&reply)))?;
        BigUint::parse_bytes(text.as_bytes(), 16)
            .ok_or_else(|| invalid().with_log(reply_log(&reply)))
    };
    let key = RsaPublicKey::new(component("modulus")?, component("publicExponent")?)
        .map_err(|err| invalid().caused_by(&err))?;
    let encrypted = key
        .encrypt(&mut OsRng, Pkcs1v15Encrypt, phone.as_bytes())
        .map_err(|err| invalid().caused_by(&err))?;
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
            )
            .with_log(reply_log(&reply)));
        }
        let request_id = reply["result"]["sim_sessionid"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 1024)
            .ok_or_else(|| invalid().with_log(reply_log(&reply)))?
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
                return Err(
                    ApiError::upstream("咪咕未确认登录，可能已取消或超时。原账号已保留")
                        .with_log(reply_log(&reply)),
                );
            }
        }
        let ticket = reply["result"]["token"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 4096)
            .ok_or_else(|| invalid().with_log(reply_log(&reply)))?;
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
        if !status.is_success() {
            return Err(invalid().with_log(upstream::failure(response).await));
        }
        let Some(music_session) = music_session else {
            return Err(invalid().with_log(upstream::failure(response).await));
        };
        upstream::debug_unread(response, Method::GET, started);
        let account = Account { music_session };
        // Do not use the passport cookie jar to validate the new music login.
        let verifier = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(network)?;
        let mut details = CheckDetails::default();
        match account.check(&verifier, &mut details).await {
            (Outcome::Valid, updated) => Ok(Some(updated.unwrap_or(account))),
            _ => Err(
                ApiError::upstream("手机已确认，咪咕音乐未能验证登录，原账号已保留")
                    .with_log(details.upstream),
            ),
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
        let mut value = HeaderValue::from_str(raw).map_err(|err| invalid().caused_by(&err))?;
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
        let value = match self.header() {
            Ok(value) => value,
            Err(err) => {
                details.upstream = err.detail();
                return (Outcome::Unknown, None);
            }
        };
        let started = Instant::now();
        let res = match client.get(CHECK).header("pacmtoken", value).send().await {
            Ok(res) => res,
            Err(err) => {
                details.upstream = UpstreamLog::network(&err);
                return (Outcome::TemporaryFailure, None);
            }
        };
        details.upstream.status = Some(res.status());
        if res.status() == StatusCode::UNAUTHORIZED {
            details.upstream = upstream::failure(res).await;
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
        let data = match json(res, Method::GET, started).await {
            Ok(data) => data,
            Err(err) => {
                details.upstream = UpstreamLog {
                    status: details.upstream.status,
                    ..err.detail()
                };
                return (Outcome::TemporaryFailure, None);
            }
        };
        let code = data.get("returnCode").or_else(|| data.get("code"));
        details.upstream.code = code.and_then(UpstreamLog::code_value);
        let code = code.and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        });
        let result = match code.as_deref() {
            Some("000000" | "0000" | "0") if data["success"] != false => {
                let updated = replacement
                    .filter(|v| v != &self.music_session)
                    .map(|music_session| Self { music_session })
                    .filter(|a| a.header().is_ok());
                (Outcome::Valid, updated)
            }
            Some("850001" | "850005") => (Outcome::Expired, None),
            Some("850002" | "850003") => (Outcome::TemporaryFailure, None),
            _ => (Outcome::Unknown, None),
        };
        if result.0 != Outcome::Valid {
            details.upstream = UpstreamLog {
                code: details.upstream.code.take(),
                ..data.detail()
            };
        }
        result
    }
}
