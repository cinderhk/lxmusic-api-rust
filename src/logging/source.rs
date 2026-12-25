//! Data received from a dependency, kept separate from the public API message.
//! No lookup by error text, translation, inferred status or synthetic reason.
use super::sanitize::{MAX_BODY, mask_response, safe_text};
use axum::http::StatusCode;
use std::{error::Error, sync::Arc};

#[derive(Clone, Debug, Default)]
pub(crate) struct UpstreamLog {
    pub status: Option<StatusCode>,
    pub error: Option<Arc<str>>,
    pub response: Option<Arc<str>>,
    pub code: Option<serde_json::Value>,
    pub sqlite_code: Option<i32>,
    pub incomplete: bool,
}

impl UpstreamLog {
    pub fn http(status: StatusCode) -> Self {
        Self {
            status: Some(status),
            ..Self::default()
        }
    }

    pub fn http_status(&self) -> Option<u16> {
        self.status.map(|s| s.as_u16())
    }

    // A platform code can be a string with leading zeros. Keep its JSON type
    // separate from any numeric conversion used by the account state machine.
    pub fn code_value(value: &serde_json::Value) -> Option<serde_json::Value> {
        match value {
            serde_json::Value::String(s) => Some(safe_text(s).into()),
            serde_json::Value::Number(_) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn code_json(&self) -> Option<String> {
        self.code.as_ref().map(serde_json::Value::to_string)
    }

    // A handled upstream error can still result in HTTP 200 (e.g. optional
    // cover art or a QR poll with a longer retry interval).
    pub fn warn(&self, platform: &str, operation: &str) {
        tracing::warn!(
            platform,
            operation,
            upstream_status = self.http_status(),
            code = self.code_json().as_deref(),
            error = self.error.as_deref(),
            upstream_response = self.response.as_deref(),
            incomplete = self.incomplete.then_some(true),
            "Upstream request failed"
        );
    }

    pub fn text(text: &str) -> Self {
        Self {
            error: (!text.is_empty()).then(|| safe_text(text).into()),
            incomplete: text.len() > MAX_BODY,
            ..Self::default()
        }
    }

    pub fn capture(error: &dyn Error) -> Self {
        // Preserve the SDK's Display text and its underlying causes. Debug
        // can include the entire request, with headers and credentials.
        let mut text = error.to_string();
        let mut cause = error.source();
        for _ in 0..16 {
            let Some(next) = cause else { break };
            let message = next.to_string();
            if !message.is_empty() && !text.ends_with(&message) {
                if !text.is_empty() {
                    text.push_str(": ");
                }
                text.push_str(&message);
            }
            cause = next.source();
        }
        let mut log = Self::text(&text);
        log.incomplete |= cause.is_some();
        log
    }

    pub fn network(error: &reqwest::Error) -> Self {
        Self {
            status: error.status(),
            ..Self::capture(error)
        }
    }

    pub fn with_response(mut self, bytes: &[u8]) -> Self {
        if !bytes.is_empty() {
            self.incomplete |= bytes.len() > MAX_BODY;
            let prefix = &bytes[..bytes.len().min(MAX_BODY)];
            let text = match std::str::from_utf8(prefix) {
                Ok(text) => text,
                Err(err) if err.error_len().is_none() => {
                    self.incomplete = true;
                    std::str::from_utf8(&prefix[..err.valid_up_to()]).unwrap_or_default()
                }
                Err(_) => {
                    self.incomplete = true;
                    return self;
                }
            };
            if !text.is_empty() {
                self.response = Some(mask_response(text).into());
            }
        }
        self
    }
}
