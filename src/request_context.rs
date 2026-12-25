use axum::http::{HeaderMap, HeaderValue};
use opentelemetry::{
    Context,
    propagation::TextMapPropagator,
    trace::{SpanContext, TraceContextExt},
};
use opentelemetry_http::{HeaderExtractor, HeaderInjector};
use opentelemetry_sdk::{
    propagation::TraceContextPropagator,
    trace::{IdGenerator, RandomIdGenerator},
};
use std::{
    future::Future,
    sync::{Arc, OnceLock},
};
use tracing::Instrument;
use uuid::Uuid;

pub const REQUEST_ID_HEADER: &str = "x-request-id";

tokio::task_local! {
    static CURRENT: RequestContext;
}

/// Business request ID and W3C trace context travel together, but are distinct IDs.
#[derive(Clone)]
pub struct RequestContext {
    request_id: String,
    context: Context,
    span: tracing::Span,
    pub(crate) fields: Arc<OnceLock<crate::logging::RequestFields>>,
}

impl RequestContext {
    pub fn from_headers(headers: &HeaderMap) -> Self {
        let request_id = single_header(headers, REQUEST_ID_HEADER)
            .filter(|value| valid_request_id(value))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("req_{}", Uuid::now_v7().simple()));
        let mut carrier = HeaderMap::new();
        if let Some(value) = single_header(headers, "traceparent").and_then(normalize_traceparent) {
            carrier.insert("traceparent", value);
            let states: Result<Vec<_>, _> = headers
                .get_all("tracestate")
                .iter()
                .map(|v| v.to_str())
                .collect();
            if let Ok(states) = states {
                if let Ok(value) = HeaderValue::from_str(&states.join(",")) {
                    carrier.insert("tracestate", value);
                }
            }
        }
        let remote = TraceContextPropagator::new()
            .extract_with_context(&Context::new(), &HeaderExtractor(&carrier));
        let span = remote.span();
        let parent = span.span_context();
        let generator = RandomIdGenerator::default();
        let trace_id = if parent.is_valid() {
            parent.trace_id()
        } else {
            generator.new_trace_id()
        };
        let span_id = generator.new_span_id();
        let context = Context::new().with_remote_span_context(SpanContext::new(
            trace_id,
            span_id,
            parent.trace_flags(),
            false,
            parent.trace_state().clone(),
        ));
        let span = tracing::error_span!("request", request_id = %request_id);
        Self {
            request_id,
            context,
            span,
            fields: Arc::default(),
        }
    }

    pub(crate) fn background() -> Self {
        Self::from_headers(&HeaderMap::new())
    }

    pub fn capture() -> Option<Self> {
        CURRENT.try_with(Clone::clone).ok()
    }

    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    /// HTTP requests and message producers use the same text-map carrier.
    pub fn inject(&self, headers: &mut HeaderMap) {
        self.inject_response(headers);
        headers.remove("traceparent");
        headers.remove("tracestate");
        TraceContextPropagator::new().inject_context(&self.context, &mut HeaderInjector(headers));
        if headers
            .get("tracestate")
            .is_some_and(|v| v.as_bytes().is_empty())
        {
            headers.remove("tracestate");
        }
    }

    pub fn inject_response(&self, headers: &mut HeaderMap) {
        headers.insert(
            REQUEST_ID_HEADER,
            HeaderValue::from_str(&self.request_id).unwrap(),
        );
    }

    pub async fn scope<F: Future>(self, future: F) -> F::Output {
        let span = self.span.clone();
        CURRENT.scope(self, future.instrument(span)).await
    }

    pub fn in_scope<F: FnOnce() -> T, T>(&self, job: F) -> T {
        CURRENT.sync_scope(self.clone(), || self.span.in_scope(job))
    }

    // Tokio task-local values do not cross spawn_blocking boundaries.
    pub(crate) fn wrap<F: FnOnce() -> T, T>(job: F) -> impl FnOnce() -> T {
        let context = Self::capture();
        move || match context {
            Some(context) => context.in_scope(job),
            None => job(),
        }
    }
}

fn valid_request_id(value: &str) -> bool {
    let Some(value) = value.strip_prefix("req_") else {
        return false;
    };
    value.len() == 32
        && value.bytes().all(|b| b.is_ascii_hexdigit())
        && Uuid::parse_str(value)
            .is_ok_and(|id| id.get_version_num() == 7 && id.get_variant() == uuid::Variant::RFC4122)
}

pub(crate) fn single_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    if headers.get_all(name).iter().count() != 1 {
        return None;
    }
    headers.get(name)?.to_str().ok()
}

// Enforce W3C wire widths/lowercase before SDK parsing; ignore reserved flags.
fn normalize_traceparent(value: &str) -> Option<HeaderValue> {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() < 55
        || !bytes.is_ascii()
        || bytes[2] != b'-'
        || bytes[35] != b'-'
        || bytes[52] != b'-'
    {
        return None;
    }
    let hex = |part: &[u8]| {
        part.iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    };
    if !hex(&bytes[..2])
        || !hex(&bytes[3..35])
        || !hex(&bytes[36..52])
        || !hex(&bytes[53..55])
        || &value[..2] == "ff"
        || bytes[3..35].iter().all(|b| *b == b'0')
        || bytes[36..52].iter().all(|b| *b == b'0')
        || (&value[..2] == "00" && bytes.len() != 55)
        || (bytes.len() > 55 && bytes[55] != b'-')
    {
        return None;
    }
    let flags = u8::from_str_radix(&value[53..55], 16).ok()? & 1;
    HeaderValue::from_str(&format!(
        "00-{}-{}-{flags:02x}",
        &value[3..35],
        &value[36..52]
    ))
    .ok()
}
