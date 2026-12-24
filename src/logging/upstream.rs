use super::{MASK, body, error_reason, headers, preview, url};
use crate::{
    error::{ApiError, Result},
    request_context::RequestContext,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, RequestBuilder, Response};
use serde_json::Value;
use std::{borrow::Cow, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Public,
    Private,
    Login,
    Media,
    Notification,
}

impl Kind {
    fn private(self) -> bool {
        !matches!(self, Self::Public | Self::Media)
    }
}

pub(crate) enum ReadError {
    Limit,
    Network(reqwest::Error),
}

// Avoid logging usable sign-in credentials. Unlike the request preview this has
// no field, array, string or nesting cutoffs and never translates error text.
fn mask_login_fields(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::Object(fields) => {
            for (name, child) in fields {
                let name = name.to_ascii_lowercase().replace(['_', '-'], "");
                if (name.ends_with("token")
                    || name.starts_with("sessionid")
                    || matches!(
                        name.as_str(),
                        "simsessionid"
                            | "cookie"
                            | "setcookie"
                            | "authorization"
                            | "password"
                            | "redirecturl"
                            | "qrcodeindexurl"
                            | "qrcode"
                            | "qrcodekey"
                            | "key"
                            | "qr"
                            | "ticket"
                            | "sidtt"
                            | "sidguard"
                            | "secuparams"
                            | "musicu"
                            | "musickey"
                            | "authst"
                    ))
                    && !child.is_null()
                    && child.as_str() != Some("")
                {
                    *child = Value::String(MASK.into());
                    changed = true;
                } else {
                    changed |= mask_login_fields(child);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                changed |= mask_login_fields(child);
            }
        }
        _ => {}
    }
    changed
}

pub(crate) fn login_body(text: &str) -> Cow<'_, str> {
    let Ok(mut value) = serde_json::from_str::<Value>(text) else {
        return Cow::Borrowed(text);
    };
    // The JSON-lines formatter also unwraps a JSON document encoded as a string.
    if let Some(inner) = value.as_str()
        && inner.trim_start().starts_with(['{', '['])
        && let Ok(decoded) = serde_json::from_str::<Value>(inner)
    {
        value = decoded;
    }
    if mask_login_fields(&mut value) {
        return Cow::Owned(value.to_string());
    }
    Cow::Borrowed(text)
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
    let result = async {
        if response.status().is_success()
            && response.content_length().is_some_and(|n| n > limit as u64)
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
    .await;
    if tracing::enabled!(tracing::Level::DEBUG) {
        let private = kind.private();
        let target = response.url();
        let text = std::str::from_utf8(bytes).ok();
        let raw = text.and_then(|text| match kind {
            Kind::Login | Kind::Notification if result.is_err() => None,
            Kind::Login | Kind::Notification => Some(login_body(text)),
            _ => Some(Cow::Borrowed(text)),
        });
        let encoded = (text.is_none() && matches!(kind, Kind::Public | Kind::Private))
            .then(|| STANDARD.encode(bytes.as_slice()));
        tracing::debug!(
            %method,
            host = target.host_str().filter(|_| private),
            path = matches!(kind, Kind::Private | Kind::Login).then(|| target.path()),
            url = (!private).then(|| url(target.as_str())).as_deref(),
            status = response.status().as_u16(),
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            bytes = bytes.len(),
            headers = (!private).then(|| headers(response.headers()).to_string()).as_deref(),
            incomplete = result.is_err().then_some(true),
            masked = matches!(&raw, Some(Cow::Owned(_))).then_some(true),
            raw = raw.as_deref(),
            raw_base64 = encoded.as_deref(),
            "Upstream response"
        );
    }
    result
}

// Status-only callers must not wait on a response body just to write a debug log.
pub(crate) fn debug_unread(
    mut response: Response,
    method: Method,
    kind: Kind,
    limit: usize,
    started: Instant,
) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let context = RequestContext::capture();
    tokio::spawn(async move {
        let read = async {
            let mut bytes = Vec::new();
            let _ = read_body(&mut response, &mut bytes, limit, &method, kind, started).await;
        };
        match context {
            Some(context) => context.scope(read).await,
            None => read.await,
        }
    });
}

pub async fn fetch(builder: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    fetch_inner(builder, limit, Kind::Public).await
}

pub(crate) async fn fetch_private(builder: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    fetch_inner(builder, limit, Kind::Private).await
}

pub(crate) async fn fetch_login(builder: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    fetch_inner(builder, limit, Kind::Login).await
}

pub(crate) async fn fetch_media(builder: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    fetch_inner(builder, limit, Kind::Media).await
}

async fn fetch_inner(builder: RequestBuilder, limit: usize, kind: Kind) -> Result<Vec<u8>> {
    let private = kind.private();
    let (client, request) = builder.build_split();
    let mut request = request.map_err(|error| network_error(error, "build"))?;
    let context = RequestContext::capture();
    if let Some(context) = &context {
        context.inject(request.headers_mut());
    }
    let method = request.method().clone();
    let target = request.url().clone();
    if !private && tracing::enabled!(tracing::Level::DEBUG) {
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
            url = %url(target.as_str()),
            headers = %headers(request.headers()),
            body = %preview(&payload),
            "Upstream request"
        );
    }
    let started = Instant::now();
    let mut status = 0;
    let mut bytes = Vec::new();
    let result: Result<()> = async {
        let mut response = client
            .execute(request)
            .await
            .map_err(|error| network_error(error, "send"))?;
        status = response.status().as_u16();
        let read = read_body(&mut response, &mut bytes, limit, &method, kind, started).await;
        if !response.status().is_success() {
            let mut error = ApiError::platform_body(axum::http::StatusCode::BAD_GATEWAY, &bytes);
            error.upstream_status = Some(response.status());
            return Err(error);
        }
        read.map_err(|error| match error {
            ReadError::Limit => {
                ApiError::upstream(format!("本地大小限制：上游响应超过 {limit} 字节"))
            }
            ReadError::Network(error) => network_error(error, "body"),
        })
    }
    .await;
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    if let Err(error) = result {
        if private {
            tracing::error!(%method, status, elapsed_ms, "Upstream request failed");
        } else {
            tracing::error!(%method, url = %url(target.as_str()), status, elapsed_ms, error = %error_reason(&error), "Upstream request failed");
        }
        return Err(error);
    }
    Ok(bytes)
}

fn network_error(error: reqwest::Error, phase: &str) -> ApiError {
    let timeout = error.is_timeout();
    let connect = error.is_connect();
    let error = ApiError::from(error);
    tracing::debug!(
        phase,
        transport_error = error.message.as_str(),
        "Upstream transport error"
    );
    tracing::error!(phase, timeout, connect, error = %error_reason(&error), "Upstream network error");
    error
}
