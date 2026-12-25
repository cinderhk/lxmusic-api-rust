use crate::{
    app::AppState,
    config::Config,
    error::{ApiError, Result},
    kwm,
    logging::{RequestFields, UpstreamLog, upstream},
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use moka::future::Cache;
use ring::hmac;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

enum MediaKey {
    Kuwo(Vec<u8>),
    Qishui([u8; 16]),
}

struct Ticket {
    url: String,
    key: MediaKey,
    content_type: &'static str,
}
impl Ticket {
    fn decode(&self, mut data: Vec<u8>) -> Result<Bytes> {
        match &self.key {
            MediaKey::Qishui(key) => crate::cenc::decode(&mut data, key)?,
            MediaKey::Kuwo(key) => {
                kwm::decode(&mut data, key, 0)?;
                if !data.starts_with(b"fLaC") && !data.starts_with(b"OggS") {
                    return Err(ApiError::upstream("音频解密结果不是有效 FLAC/OGG"));
                }
            }
        }
        Ok(Bytes::from(data))
    }
}

pub struct MediaService {
    signing_key: hmac::Key,
    client: reqwest::Client,
    config: Arc<Config>,
    tickets: Cache<String, Arc<Ticket>>,
    data: Cache<String, Bytes>,
    downloads: Arc<Semaphore>,
}
impl MediaService {
    pub fn new(config: Arc<Config>) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let ttl = Duration::from_secs(config.media.ttl_secs);
        Ok(Self {
            signing_key: hmac::Key::generate(hmac::HMAC_SHA256, &ring::rand::SystemRandom::new())
                .map_err(|_| "Cannot initialize media link signing")?,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(90))
                .connect_timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::limited(5))
                .build()?,
            tickets: Cache::builder()
                .max_capacity(config.cache.max_entries.max(1024))
                .time_to_live(ttl)
                .build(),
            data: Cache::builder()
                .max_capacity(config.media.cache_bytes)
                .weigher(|_: &String, b: &Bytes| b.len().min(u32::MAX as usize) as u32)
                .time_to_live(ttl)
                .build(),
            downloads: Arc::new(Semaphore::new(config.media.max_downloads)),
            config,
        })
    }
    pub async fn register_kuwo(&self, url: &str, ekey: &str, format: &str) -> Result<String> {
        tracing::debug!(platform = "kw", url = %crate::logging::origin(url), format, "Encrypted audio registered");
        let key = kwm::derive_key(ekey)?;
        let parsed = reqwest::Url::parse(url)
            .map_err(|err| ApiError::upstream("酷我音频地址无效").caused_by(&err))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::upstream("酷我音频协议无效"));
        }
        let content_type = if format == "mflac" {
            "audio/flac"
        } else if format == "mgg" {
            "audio/ogg"
        } else {
            return Err(ApiError::upstream("酷我加密音频格式不受支持"));
        };
        self.register_ticket(Ticket {
            url: url.into(),
            key: MediaKey::Kuwo(key),
            content_type,
        })
        .await
    }
    pub async fn register_qishui(&self, url: &str, spade: &str) -> Result<String> {
        tracing::debug!(platform = "qishui", url = %crate::logging::origin(url), "Encrypted audio registered");
        let key = crate::cenc::spade_key(spade)?;
        let parsed = reqwest::Url::parse(url)
            .map_err(|err| ApiError::upstream("汽水音频地址无效").caused_by(&err))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ApiError::upstream("汽水音频协议无效"));
        }
        self.register_ticket(Ticket {
            url: url.into(),
            key: MediaKey::Qishui(key),
            content_type: "audio/mp4",
        })
        .await
    }
    async fn register_ticket(&self, ticket: Ticket) -> Result<String> {
        let mut random = [0; 24];
        getrandom::getrandom(&mut random).map_err(|err| {
            ApiError::upstream("无法生成播放令牌").with_log(UpstreamLog::text(&err.to_string()))
        })?;
        let token = hex::encode(random);
        self.tickets.insert(token.clone(), Arc::new(ticket)).await;
        // Players issue HEAD and repeated Range requests without custom headers.
        let expires = crate::providers::epoch() + self.config.media.ttl_secs;
        let path = format!("/media/{token}?expires={expires}");
        let signature = hex::encode(hmac::sign(&self.signing_key, path.as_bytes()));
        Ok(format!(
            "{}{path}&signature={signature}",
            self.config.server.public_url.trim_end_matches('/')
        ))
    }
    async fn load(
        &self,
        token: &str,
        ticket: Arc<Ticket>,
        cache: &mut &'static str,
    ) -> Result<Bytes> {
        if let Some(bytes) = self.data.get(token).await {
            *cache = "hit";
            return Ok(bytes);
        }
        self.data
            .try_get_with_by_ref(token, async {
                *cache = "miss";
                let qishui = matches!(ticket.key, MediaKey::Qishui(_));
                tracing::debug!(
                    cache = "miss",
                    permits = self.downloads.available_permits(),
                    platform = if qishui { "qishui" } else { "kw" },
                    "Audio cache"
                );
                let permit = self.downloads.clone().try_acquire_owned().map_err(|err| {
                    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "音频解密队列已满").caused_by(&err)
                })?;
                let limit = self.config.media.max_file_bytes;
                let response = upstream::fetch_response(
                    self.client.get(&ticket.url),
                    limit,
                    upstream::Kind::Media,
                )
                .await?;
                let status = response.status;
                let data = response.bytes;
                // A CDN can send an error document with HTTP 200. Keep only
                // that document on failure, never bytes from an audio stream.
                let document = data
                    .iter()
                    .take(256)
                    .copied()
                    .find(|b| !b.is_ascii_whitespace());
                let diagnostic = matches!(document, Some(b'{' | b'[' | b'<'))
                    .then(|| UpstreamLog::http(status).with_response(&data));
                let started = Instant::now();
                tracing::debug!(
                    bytes = data.len(),
                    algorithm = if qishui { "CENC" } else { "QMC" },
                    "Audio decryption started"
                );
                let data = tokio::task::spawn_blocking(
                    crate::request_context::RequestContext::wrap(move || {
                        // 请求被取消后，已开始的阻塞任务仍会运行，直到结束才归还名额。
                        let _permit = permit;
                        ticket.decode(data)
                    }),
                )
                .await
                .map_err(|err| {
                    ApiError::upstream("音频解密任务失败")
                        .caused_by(&err)
                        .with_http_status(status)
                })?
                .map_err(|err| {
                    let mut detail = err.detail();
                    detail.status = Some(status);
                    if let Some(document) = diagnostic {
                        detail.response = document.response;
                        detail.incomplete |= document.incomplete;
                    }
                    err.with_log(detail)
                })?;
                tracing::debug!(
                    bytes = data.len(),
                    elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                    "Audio decryption completed"
                );
                Ok(data)
            })
            .await
            .map_err(|e: Arc<ApiError>| (*e).clone())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MediaProof {
    expires: u64,
    signature: String,
}

pub(crate) async fn serve(
    State(state): State<AppState>,
    Path(token): Path<String>,
    proof: std::result::Result<Query<MediaProof>, QueryRejection>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response> {
    let Query(proof) = proof.map_err(|err| {
        RequestFields::rejected("query", err.status());
        crate::signature::denied()
    })?;
    let service = &state.providers.media;
    let mut tag = [0; 32];
    let path = format!("/media/{token}?expires={}", proof.expires);
    let now = crate::providers::epoch();
    if proof.expires <= now {
        tracing::debug!(expires_at = proof.expires, now, "Media request rejected");
        return Err(crate::signature::denied());
    }
    if hex::decode_to_slice(&proof.signature, &mut tag).is_err()
        || hmac::verify(&service.signing_key, path.as_bytes(), &tag).is_err()
    {
        tracing::debug!(field = "signature", "Media request rejected");
        return Err(crate::signature::denied());
    }
    let ticket = service.tickets.get(&token).await.ok_or_else(|| {
        tracing::debug!(ticket_present = false, "Media request rejected");
        ApiError::missing("播放地址已过期，请重新取链")
    })?;
    let content_type = ticket.content_type;
    let platform = if matches!(ticket.key, MediaKey::Qishui(_)) {
        "qishui"
    } else {
        "kw"
    };
    let mut cache = "shared";
    let data = service.load(&token, ticket, &mut cache).await;
    RequestFields {
        platform: Some(platform),
        cache: Some(cache),
        ..Default::default()
    }
    .record();
    let data = data?;
    let len = data.len();
    let requested = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (start, end, status) = match requested {
        None => (0, len.saturating_sub(1), StatusCode::OK),
        Some(value) => match parse_range(value, len) {
            Some((start, end)) => (start, end, StatusCode::PARTIAL_CONTENT),
            None => {
                tracing::debug!(field = "range", bytes = len, "Media request rejected");
                return Ok((
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{len}"))],
                )
                    .into_response());
            }
        },
    };
    let count = if len == 0 { 0 } else { end - start + 1 };
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, count)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, no-store");
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response
        .body(if method == Method::HEAD {
            Body::empty()
        } else {
            Body::from(data.slice(start..start + count))
        })
        .map_err(|err| ApiError::upstream("生成音频响应失败").caused_by(&err))
}
pub(crate) fn parse_range(value: &str, len: usize) -> Option<(usize, usize)> {
    if len == 0 {
        return None;
    }
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if start.is_empty() {
        let suffix = end.parse::<usize>().ok()?;
        if suffix == 0 {
            return None;
        }
        return Some((len.saturating_sub(suffix), len - 1));
    }
    let start = start.parse::<usize>().ok()?;
    let end = if end.is_empty() {
        len - 1
    } else {
        end.parse::<usize>().ok()?.min(len - 1)
    };
    (start < len && start <= end).then_some((start, end))
}
