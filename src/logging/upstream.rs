use super::{
    UpstreamLog,
    sanitize::{MAX_BODY, body, headers, preview, url},
};
use crate::{
    error::{ApiError, Result},
    request_context::RequestContext,
};
use reqwest::{Method, RequestBuilder, Response};
use serde_json::Value;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Public,
    Private,
    Login,
    Media,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "account",
            Self::Login => "login",
            Self::Media => "media",
        }
    }
}

pub(crate) enum ReadError {
    Limit,
    Network(reqwest::Error),
}

// Status-only callers retain the actual HTTP failure body when available.
pub(crate) async fn failure(mut response: Response) -> UpstreamLog {
    let status = response.status();
    let mut bytes = Vec::new();
    let mut log = UpstreamLog::http(status);
    if let Err(err) = read_limited(&mut response, &mut bytes, MAX_BODY).await {
        log.incomplete = true;
        if let ReadError::Network(err) = err {
            log.error = UpstreamLog::capture(&err).error;
        }
    }
    log.with_response(&bytes)
}

async fn read_limited(
    response: &mut Response,
    bytes: &mut Vec<u8>,
    limit: usize,
) -> std::result::Result<(), ReadError> {
    if response.status().is_success() && response.content_length().is_some_and(|n| n > limit as u64)
    {
        return Err(ReadError::Limit);
    }
    while let Some(chunk) = response.chunk().await.map_err(ReadError::Network)? {
        let remaining = limit.saturating_sub(bytes.len());
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            return Err(ReadError::Limit);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(())
}

// Read once, before parsing JSON or mapping a platform error into a local status.
pub(crate) async fn read_body(
    response: &mut Response,
    bytes: &mut Vec<u8>,
    limit: usize,
    method: &Method,
    kind: Kind,
    started: Instant,
) -> std::result::Result<(), ReadError> {
    let limit = if kind == Kind::Media && !response.status().is_success() {
        limit.min(MAX_BODY)
    } else {
        limit
    };
    let result = read_limited(response, bytes, limit).await;
    if tracing::enabled!(tracing::Level::DEBUG) {
        tracing::debug!(
            %method,
            kind = kind.name(),
            host = response.url().host_str(),
            upstream_status = response.status().as_u16(),
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            bytes = bytes.len(),
            incomplete = result.is_err().then_some(true),
            "Upstream response"
        );
    }
    result
}

// A successful sign-in redirect needs only its headers.
pub(crate) fn debug_unread(response: Response, method: Method, started: Instant) {
    tracing::debug!(
        %method,
        kind = "login",
        host = response.url().host_str(),
        upstream_status = response.status().as_u16(),
        elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
        "Upstream response"
    );
}

pub(crate) struct HttpBody {
    pub status: reqwest::StatusCode,
    pub bytes: Vec<u8>,
}

impl HttpBody {
    pub fn into_text(self) -> Result<String> {
        String::from_utf8(self.bytes).map_err(|err| {
            ApiError::platform_body(reqwest::StatusCode::BAD_GATEWAY, err.as_bytes())
                .with_http_status(self.status)
                .caused_by(&err)
        })
    }
}

pub async fn fetch(builder: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    Ok(fetch_response(builder, limit, Kind::Public).await?.bytes)
}

pub(crate) async fn fetch_response(
    builder: RequestBuilder,
    limit: usize,
    kind: Kind,
) -> Result<HttpBody> {
    let started = Instant::now();
    let (client, request) = builder.build_split();
    let mut request = request?;
    let context = RequestContext::capture();
    if let Some(context) = &context {
        context.inject(request.headers_mut());
    }
    let method = request.method().clone();
    if kind != Kind::Public {
        tracing::debug!(%method, kind = kind.name(), host = request.url().host_str(), "Upstream request");
    }
    if kind == Kind::Public && tracing::enabled!(tracing::Level::DEBUG) {
        let content_type = request
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let payload = request
            .body()
            .and_then(|b| b.as_bytes())
            .map(|b| body(b, content_type))
            .unwrap_or(Value::Null);
        tracing::debug!(
            %method,
            url = %url(request.url().as_str()),
            headers = %headers(request.headers()),
            body = %preview(&payload),
            "Upstream request"
        );
    }
    // The caller knows whether this is fatal, an optional request or a retry.
    // Leave the full diagnostic for that boundary, including successful HTTP
    // responses that the provider later rejects.
    let mut response = client.execute(request).await?;
    let status = response.status();
    let mut bytes = Vec::new();
    let read = read_body(&mut response, &mut bytes, limit, &method, kind, started).await;
    if !status.is_success() {
        let error = ApiError::platform_body(reqwest::StatusCode::BAD_GATEWAY, &bytes);
        let mut detail = error.detail();
        detail.status = Some(status);
        if let Err(failure) = read {
            detail.incomplete = true;
            if let ReadError::Network(err) = failure {
                detail.error = UpstreamLog::capture(&err).error;
            }
        }
        return Err(error.with_log(detail));
    }
    if let Err(failure) = read {
        let error = match failure {
            ReadError::Limit => ApiError::response_limit(limit),
            ReadError::Network(err) => ApiError::from(err),
        };
        let detail = UpstreamLog {
            status: Some(status),
            incomplete: true,
            ..error.detail()
        };
        return Err(error.with_log(detail));
    }
    Ok(HttpBody { status, bytes })
}
