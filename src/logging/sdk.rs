//! Preserve SDK messages and any actual response exposed by the SDK.
use super::UpstreamLog;
use crate::model::Source;
use kugou_sdk::KugouError;
use netease_qq_music_api::MusicClientError;

pub(crate) fn music_detail(error: &MusicClientError) -> UpstreamLog {
    let mut log = UpstreamLog::capture(error);
    match error {
        MusicClientError::NetworkError(e) => log.status = e.status(),
        MusicClientError::NeteaseUnexpectedLoginStatus(code) => log.code = Some((*code).into()),
        _ => {}
    }
    log
}

pub(crate) fn kugou_detail(error: &KugouError) -> UpstreamLog {
    // Http and SecurityChallenge embed the body in Display, so pass the
    // original payload through the same credential filter as HTTP errors.
    match error {
        KugouError::Http { status, body, .. } => UpstreamLog {
            status: axum::http::StatusCode::from_u16(*status).ok(),
            ..UpstreamLog::default()
        }
        .with_response(body.as_bytes()),
        KugouError::SecurityChallenge(challenge) => UpstreamLog {
            code: Some(super::sanitize::safe_text(&challenge.code).into()),
            ..UpstreamLog::default()
        }
        .with_response(challenge.body.to_string().as_bytes()),
        KugouError::Transport(e) => UpstreamLog::network(e),
        KugouError::Business {
            code,
            message,
            body,
        } => UpstreamLog {
            code: Some((*code).into()),
            ..UpstreamLog::text(message)
        }
        .with_response(body.to_string().as_bytes()),
        KugouError::Protocol { body, .. } => {
            UpstreamLog::capture(error).with_response(body.as_bytes())
        }
        KugouError::UnexpectedResponse { data, .. } => {
            UpstreamLog::capture(error).with_response(data.to_string().as_bytes())
        }
        _ => UpstreamLog::capture(error),
    }
}

// The SDK exposes the envelope separately. The typed data may contain
// credentials or a whole user profile, even when a postcondition fails.
pub(crate) fn kugou_envelope<T>(reply: &kugou_sdk::ApiResponse<T>) -> UpstreamLog {
    let log = UpstreamLog {
        code: reply.upstream_status.map(Into::into),
        ..UpstreamLog::default()
    };
    if reply.extra.as_object().is_some_and(|v| !v.is_empty()) {
        log.with_response(reply.extra.to_string().as_bytes())
    } else {
        log
    }
}

fn record(source: Source, operation: &str, failure: Option<UpstreamLog>) {
    let success = failure.is_none();
    let log = failure.unwrap_or_default();
    tracing::debug!(
        platform = source.as_str(),
        operation,
        success,
        upstream_status = log.http_status(),
        code = log.code_json().as_deref(),
        error = log.error.as_deref(),
        upstream_response = log.response.as_deref(),
        incomplete = log.incomplete.then_some(true),
        "Upstream SDK result"
    );
}

pub(crate) fn music<T>(source: Source, operation: &str, result: &Result<T, MusicClientError>) {
    if tracing::enabled!(tracing::Level::DEBUG) {
        record(source, operation, result.as_ref().err().map(music_detail));
    }
}

pub(crate) fn kugou<T>(operation: &str, result: &Result<T, KugouError>) {
    if tracing::enabled!(tracing::Level::DEBUG) {
        record(
            Source::Kg,
            operation,
            result.as_ref().err().map(kugou_detail),
        );
    }
}
