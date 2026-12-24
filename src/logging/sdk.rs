//! Log only what the SDK actually exposes, never a synthesized HTTP response
//! or a serialized login session.
use super::upstream::login_body;
use crate::model::Source;
use kugou_sdk::{ApiResponse, KugouError};
use netease_qq_music_api::MusicClientError;
use serde_json::Value;

pub(crate) fn music<T>(source: Source, operation: &str, result: &Result<T, MusicClientError>) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let mut status = None;
    let mut code = None;
    match result {
        Err(MusicClientError::NetworkError(e)) => status = e.status().map(|s| s.as_u16()),
        Err(MusicClientError::NeteaseUnexpectedLoginStatus(value)) => code = Some(*value),
        _ => {}
    }
    tracing::debug!(
        platform = source.as_str(),
        operation,
        status,
        code,
        success = result.is_ok(),
        raw_available = false,
        "Upstream SDK result"
    );
}

pub(crate) fn kugou<'a, T>(
    operation: &str,
    result: &'a Result<ApiResponse<T>, KugouError>,
    data: impl FnOnce(&'a T) -> Option<&'a Value>,
) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let mut status = None;
    let mut incomplete = false;
    let mut envelope = None;
    let body = match result {
        Ok(reply) => {
            // The SDK splits the envelope from data. Typed models are not raw responses.
            envelope = Some(reply.extra.to_string());
            data(&reply.data).map(Value::to_string)
        }
        Err(KugouError::Business { body, .. }) => Some(body.to_string()),
        Err(KugouError::SecurityChallenge(challenge)) => Some(challenge.body.to_string()),
        Err(KugouError::UnexpectedResponse { data, .. }) => Some(data.to_string()),
        Err(KugouError::Http {
            status: http, body, ..
        }) => {
            status = Some(*http);
            incomplete = body.ends_with("…<truncated>");
            Some(body.clone())
        }
        Err(KugouError::Protocol { body, .. }) => {
            incomplete = body.ends_with("…<truncated>");
            Some(body.clone())
        }
        _ => None,
    };
    let raw = body.as_deref().map(login_body);
    let envelope = envelope.as_deref().map(login_body);
    tracing::debug!(
        platform = "kg",
        operation,
        status,
        success = result.is_ok(),
        raw_available = raw.is_some(),
        masked = [&raw, &envelope]
            .iter()
            .any(|v| matches!(v, Some(std::borrow::Cow::Owned(_))))
            .then_some(true),
        incomplete = incomplete.then_some(true),
        sdk_envelope = envelope.as_deref(),
        raw = raw.as_deref(),
        "Upstream SDK result"
    );
}
