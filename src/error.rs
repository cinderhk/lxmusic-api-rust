use crate::logging::UpstreamLog;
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
    log: Option<Box<UpstreamLog>>,
    pub(crate) account_issue: Option<crate::accounts::Outcome>,
}
pub type Result<T> = std::result::Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            private_detail: false,
            log: None,
            account_issue: None,
        }
    }
    pub(crate) fn from_status(status: StatusCode) -> Self {
        Self::new(status, status.canonical_reason().unwrap_or("请求失败"))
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
        let mut error = Self::new(status, String::from_utf8_lossy(bytes));
        error.private_detail = true;
        error.with_log(UpstreamLog::default().with_response(bytes))
    }
    pub fn with_upstream<T: std::fmt::Display + ?Sized>(mut self, response: &T) -> Self {
        self.private_detail = true;
        self.message = response.to_string();
        let log = self.detail().with_response(self.message.as_bytes());
        self.with_log(log)
    }
    pub(crate) fn with_http_status(self, status: StatusCode) -> Self {
        let mut detail = self.detail();
        detail.status = Some(status);
        self.with_log(detail)
    }

    pub(crate) fn caused_by(self, error: &dyn std::error::Error) -> Self {
        let mut log = self.detail();
        let source = UpstreamLog::capture(error);
        log.error = source.error;
        log.incomplete |= source.incomplete;
        self.with_log(log)
    }

    pub(crate) fn with_log(mut self, log: UpstreamLog) -> Self {
        self.log = Some(Box::new(log));
        self
    }

    pub(crate) fn detail(&self) -> UpstreamLog {
        self.log.as_deref().cloned().unwrap_or_default()
    }

    // Change only the client-facing error while retaining log-only metadata.
    pub(crate) fn for_client(mut self, mut public: Self) -> Self {
        public.log = self.log.take();
        public
    }

    pub(crate) fn response_limit(limit: usize) -> Self {
        Self::upstream(format!("本地大小限制：上游响应超过 {limit} 字节"))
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
        let detail = UpstreamLog::network(&e);
        let status = if e.is_timeout() {
            StatusCode::GATEWAY_TIMEOUT
        } else {
            StatusCode::BAD_GATEWAY
        };
        let mut error = Self::new(status, "");
        error.private_detail = true;
        error.with_log(detail)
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
