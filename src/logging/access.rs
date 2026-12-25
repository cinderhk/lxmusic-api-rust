use super::sanitize::{headers, preview};
use crate::{error::ApiError, request_context::RequestContext};
use axum::{
    body::Bytes,
    extract::{MatchedPath, Request},
    http::{Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
struct JsonPreview(Arc<str>);

// 只共享响应体和脱敏预览。每个请求各自生成响应头和请求 ID。
#[derive(Clone)]
pub(crate) struct JsonResponse {
    body: Bytes,
    preview: Option<JsonPreview>,
}

impl JsonResponse {
    pub(crate) fn new(value: Value) -> Self {
        let body = Bytes::from(value.to_string());
        let preview =
            tracing::enabled!(tracing::Level::DEBUG).then(|| JsonPreview(preview(&value).into()));
        Self { body, preview }
    }
}

impl IntoResponse for JsonResponse {
    fn into_response(self) -> Response {
        let mut response =
            ([(header::CONTENT_TYPE, "application/json")], self.body).into_response();
        if let Some(preview) = self.preview {
            response.extensions_mut().insert(preview);
        }
        response
    }
}

pub fn json(value: Value) -> Response {
    JsonResponse::new(value).into_response()
}

// Populated by the handler after validation, never by copying an arbitrary
// request body, query string, dynamic path, or a cached response.
#[derive(Default)]
pub(crate) struct RequestFields {
    pub platform: Option<&'static str>,
    pub action: Option<&'static str>,
    pub phase: Option<&'static str>,
    pub extractor_status: Option<u16>,
    pub song_id: Option<String>,
    pub quality: Option<&'static str>,
    pub cache: Option<&'static str>,
}

impl RequestFields {
    // Axum can include submitted field values in its rejection text. Never
    // echo a malformed admin request, phone number, or playback signature.
    pub fn rejected(phase: &'static str, status: axum::http::StatusCode) {
        Self {
            phase: Some(phase),
            extractor_status: Some(status.as_u16()),
            ..Default::default()
        }
        .record();
    }

    pub fn record(self) {
        if let Some(ctx) = RequestContext::capture() {
            let _ = ctx.fields.set(self);
        }
    }
}

#[derive(Clone)]
pub(crate) struct LoginResult(pub String);

#[derive(Clone, Copy)]
struct CacheLog(&'static str);

pub(crate) fn cache_response(value: impl IntoResponse, cache: &'static str) -> Response {
    // Cache outcomes belong to the individual HTTP response, never the shared value.
    let mut response = value.into_response();
    response.extensions_mut().insert(CacheLog(cache));
    response
}

pub async fn request(mut request: Request, next: Next) -> Response {
    let context = RequestContext::from_headers(request.headers());
    context.inject_response(request.headers_mut());
    context
        .clone()
        .scope(async move {
            let started = Instant::now();
            let method = request.method().clone();
            let route = request.extensions().get::<MatchedPath>().cloned();
            // Emit one access record when the response is ready, including debug details there.
            let debug = tracing::enabled!(tracing::Level::DEBUG);
            let request_headers = debug.then(|| headers(request.headers()).to_string());
            let mut response = next.run(request).await;
            if (response.status().is_client_error() || response.status().is_server_error())
                && response.extensions().get::<ApiError>().is_none()
            {
                let old_headers = response.headers().clone();
                let status = response.status();
                response = ApiError::from_status(status).into_response();
                for (name, value) in &old_headers {
                    if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
                        response.headers_mut().append(name.clone(), value.clone());
                    }
                }
                if method == Method::HEAD {
                    *response.body_mut() = axum::body::Body::empty();
                }
            }
            context.inject_response(response.headers_mut());
            let status = response.status().as_u16();
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let empty = RequestFields::default();
            let fields = context.fields.get().unwrap_or(&empty);
            let cache = response
                .extensions()
                .get::<CacheLog>()
                .map(|v| v.0)
                .or(fields.cache);
            let response_headers = debug.then(|| headers(response.headers()).to_string());
            let detail = response
                .extensions()
                .get::<ApiError>()
                .map(ApiError::detail)
                .unwrap_or_default();
            let result = response
                .extensions()
                .get::<LoginResult>()
                .map(|v| v.0.as_str());
            let body = response
                .extensions()
                .get::<JsonPreview>()
                .map(|p| p.0.as_ref());
            let content_length = response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            let content_range = response
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok());
            let retry_after_secs = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
            macro_rules! access {
                ($level:expr, $message:literal) => {
                    tracing::event!(
                        $level,
                        method = method.as_str(),
                        path = route.as_ref().map(MatchedPath::as_str),
                        status,
                        elapsed_ms,
                        platform = fields.platform,
                        action = fields.action,
                        phase = fields.phase,
                        extractor_status = fields.extractor_status,
                        song_id = fields.song_id.as_deref(),
                        quality = fields.quality,
                        cache,
                        result,
                        retry_after_secs,
                        content_range,
                        content_length,
                        upstream_status = detail.http_status(),
                        error = detail.error.as_deref(),
                        upstream_response = detail.response.as_deref(),
                        incomplete = detail.incomplete.then_some(true),
                        code = detail.code_json().as_deref(),
                        sqlite_code = detail.sqlite_code,
                        request_headers = request_headers.as_deref(),
                        response_headers = response_headers.as_deref(),
                        body,
                        $message
                    )
                };
            }
            match status {
                500.. => access!(tracing::Level::ERROR, "HTTP request failed"),
                400.. => access!(tracing::Level::WARN, "HTTP request failed"),
                _ => access!(tracing::Level::INFO, "HTTP request"),
            }
            response
        })
        .await
}
