use super::UpstreamLog;
use crate::{
    accounts::{Job, Mode, Outcome, RefreshFailure},
    error::ApiError,
    model::Source,
};
use serde_json::json;
use std::time::Instant;

pub(crate) struct AccountTask {
    pub operation: &'static str,
    pub phase: &'static str,
    pub mode: Option<Mode>,
    pub refresh: Option<RefreshFailure>,
    started: Instant,
}

impl AccountTask {
    pub fn new(manual: Option<&Job>) -> Self {
        Self {
            operation: match manual {
                Some(Job::Check) => "check",
                Some(Job::Renew) => "renew",
                None => "schedule",
            },
            phase: "select",
            mode: None,
            refresh: None,
            started: Instant::now(),
        }
    }

    pub fn failed(&self, source: Source, automatic: bool, error: &ApiError) {
        let d = error.detail();
        let refresh = self.refresh.as_ref();
        let state = refresh.map(|r| json!(r.state));
        let mode = self.mode.map(|m| json!(m));
        tracing::warn!(
            platform = source.as_str(),
            operation = self.operation,
            phase = self.phase,
            mode = mode.as_ref().and_then(serde_json::Value::as_str),
            automatic,
            status = error.status.as_u16(),
            upstream_status = d.http_status(),
            code = d.code_json().as_deref(),
            sqlite_code = d.sqlite_code,
            error = d.error.as_deref(),
            upstream_response = d.response.as_deref(),
            incomplete = d.incomplete.then_some(true),
            event = refresh.map(|r| r.event),
            state = state.as_ref().and_then(serde_json::Value::as_str),
            expires_at = refresh.map(|r| r.expires_at).filter(|t| *t > 0),
            renew_attempts = refresh.map(|r| r.attempts).filter(|n| *n > 0),
            next_renew = refresh.and_then(|r| r.next_renew),
            retry_after_secs = refresh.and_then(|r| r.retry_after_secs),
            elapsed_ms = self.started.elapsed().as_secs_f64() * 1000.0,
            "Account task failed"
        );
    }
}

#[derive(Default)]
pub(crate) struct CheckDetails {
    pub upstream: UpstreamLog,
    pub request_code: Option<i64>,
    pub request_subcode: Option<i64>,
    pub uin_matches: Option<bool>,
    pub user_id_matches: Option<bool>,
    pub retry_after_secs: Option<u64>,
}

impl CheckDetails {
    pub fn record(&self, source: Source, automatic: bool, outcome: Outcome, started: Instant) {
        // An unsuccessful probe is an Outcome, not an Err returned to the scheduler.
        let log = &self.upstream;
        macro_rules! log_check {
            ($level:expr) => {
                tracing::event!(
                    $level,
                    platform = source.as_str(),
                    operation = "check",
                    automatic,
                    result = json!(outcome).as_str(),
                    error = log.error.as_deref(),
                    upstream_response = log.response.as_deref(),
                    incomplete = log.incomplete.then_some(true),
                    upstream_status = log.http_status(),
                    code = log.code_json().as_deref(),
                    request_code = self.request_code,
                    request_subcode = self.request_subcode,
                    uin_matches = self.uin_matches,
                    user_id_matches = self.user_id_matches,
                    retry_after_secs = self.retry_after_secs,
                    elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                    "Account check"
                )
            };
        }
        if outcome == Outcome::Valid {
            log_check!(tracing::Level::DEBUG);
        } else {
            log_check!(tracing::Level::WARN);
        }
    }
}
