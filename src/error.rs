use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
    pub(crate) private_detail: bool,
    pub(crate) upstream_status: Option<StatusCode>,
    pub(crate) account_issue: Option<crate::accounts::Outcome>,
}
pub type Result<T> = std::result::Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            private_detail: false,
            upstream_status: None,
            account_issue: None,
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
    pub fn upstream(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, message)
    }
    pub fn missing(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
    pub fn platform<T: std::fmt::Display + ?Sized>(status: StatusCode, response: &T) -> Self {
        Self::new(status, "").with_upstream(response)
    }
    pub fn platform_body(status: StatusCode, bytes: &[u8]) -> Self {
        Self::platform(status, &String::from_utf8_lossy(bytes))
    }
    pub fn with_upstream<T: std::fmt::Display + ?Sized>(mut self, response: &T) -> Self {
        self.private_detail = true;
        self.message = response.to_string();
        self
    }
    pub fn timeout() -> Self {
        Self::new(
            StatusCode::GATEWAY_TIMEOUT,
            "本地处理超时：等待上游结果超时",
        )
    }
}
impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message.fmt(f)
    }
}
impl std::error::Error for ApiError {}
impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        use std::error::Error;
        let status = if e.is_timeout() {
            StatusCode::GATEWAY_TIMEOUT
        } else {
            StatusCode::BAD_GATEWAY
        };
        let error = e.without_url();
        let mut parts = vec![error.to_string()];
        let mut cause = error.source();
        while let Some(next) = cause {
            if parts.len() >= 8 {
                break;
            }
            parts.push(next.to_string());
            cause = next.source();
        }
        Self::platform(status, &crate::logging::safe_text(&parts.join(": ")))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let context = crate::request_context::RequestContext::capture().unwrap_or_else(|| {
            crate::request_context::RequestContext::from_headers(&axum::http::HeaderMap::new())
        });
        context.in_scope(|| {
            let message = if self.private_detail {
                if self.status == StatusCode::NOT_FOUND {"该歌曲或音质暂不可用"} else {"音乐平台请求失败"}
            } else { self.message.as_str() };
            let body = json!({"code": self.status.as_u16(), "message": message, "request_id": context.request_id()});
            let mut response = (self.status, Json(body)).into_response();
            context.inject_response(response.headers_mut());
            response.extensions_mut().insert(self);
            response
        })
    }
}
