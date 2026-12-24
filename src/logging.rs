use crate::{error::ApiError, request_context::RequestContext};
use axum::{
    body::Bytes,
    extract::Request,
    http::{HeaderMap, Method, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use reqwest::Url;
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock},
    time::Instant,
};

mod json_lines;
mod reason;
pub(crate) mod sdk;
pub(crate) mod upstream;
pub use json_lines::JsonLines;
pub use reason::error_reason;
pub use upstream::fetch;
pub(crate) use upstream::fetch_private;

const MASK: &str = "***";
const MAX_BODY: usize = 65_536;

fn clip(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut result: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        result.push_str("…[truncated]");
    }
    result
}

fn sensitive(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace(['_', '-'], "");
    [
        "token",
        "secret",
        "password",
        "cookie",
        "auth",
        "sig",
        "session",
        "csrf",
        "credential",
        "accesskey",
        "qimei",
        "helios",
        "medusa",
        "spade",
        "deviceid",
        "androidid",
        "installid",
        "phone",
        "msisdn",
        "fingerprint",
        "ticket",
    ]
    .iter()
    .any(|part| key.contains(part))
        || key.ends_with("key")
        || matches!(
            key.as_str(),
            "q" | "params"
                | "authst"
                | "musicu"
                | "user"
                | "userid"
                | "username"
                | "uid"
                | "uin"
                | "qq"
                | "appuid"
                | "localuid"
                | "payuid"
                | "loginuid"
                | "loginsid"
                | "iid"
                | "oaid"
                | "pwd"
                | "pass"
                | "passwd"
                | "policy"
                | "guid"
                | "account"
                | "accountid"
        )
}

pub(crate) fn safe_text(raw: &str) -> String {
    static URL_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    static FIELD_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    let text: String = raw
        .chars()
        .take(8192)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let urls =
        URL_PATTERN.get_or_init(|| regex::Regex::new(r#"(?i)https?://[^\s\"'<>]+"#).unwrap());
    let text = urls.replace_all(&text, |caps: &regex::Captures<'_>| url(&caps[0]));
    let fields = FIELD_PATTERN.get_or_init(|| {
        regex::Regex::new(r#"["']?([A-Za-z][A-Za-z0-9_-]*)["']?\s*[:=]\s*"#).unwrap()
    });
    let mut output = String::new();
    let mut copied = 0;
    for field in fields.captures_iter(&text) {
        let start = field.get(0).unwrap().end();
        if start < copied || !sensitive(&field[1]) {
            continue;
        }
        let tail = &text[start..];
        let end = if let Some(quote @ ('"' | '\'')) = tail.chars().next() {
            let mut escaped = false;
            let mut end = tail.len();
            for (index, c) in tail.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == quote {
                    end = index + c.len_utf8();
                    break;
                }
            }
            end
        } else if field[1].to_ascii_lowercase().contains("cookie") {
            tail.len()
        } else {
            let scheme = ["Bearer ", "Basic "]
                .iter()
                .find(|prefix| {
                    tail.get(..prefix.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
                })
                .map_or(0, |prefix| prefix.len());
            scheme
                + tail[scheme..]
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, ',' | ';' | '&' | '}' | ']' | '"' | '\'')
                    })
                    .unwrap_or(tail.len() - scheme)
        };
        output.push_str(&text[copied..start]);
        output.push_str(MASK);
        copied = start + end;
    }
    output.push_str(&text[copied..]);
    clip(&output, 2048)
}

pub fn url(raw: &str) -> String {
    let relative = raw.starts_with('/');
    let parsed = if relative {
        Url::parse(&format!("http://request.invalid{raw}"))
    } else {
        Url::parse(raw)
    };
    let Ok(mut parsed) = parsed else {
        return "[invalid URL]".into();
    };
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_fragment(None);
    if parsed.path().contains("/media/") {
        let mut segments: Vec<_> = parsed.path().split('/').collect();
        for index in 1..segments.len() {
            if segments[index - 1] == "media" {
                segments[index] = MASK;
            }
        }
        parsed.set_path(&segments.join("/"));
    }
    let pairs: Vec<_> = parsed
        .query_pairs()
        .take(64)
        .map(|(key, value)| {
            let value = if sensitive(&key) {
                MASK.into()
            } else if value.starts_with("http://") || value.starts_with("https://") {
                // Nested URLs are opaque to avoid recursive/unbounded query expansion.
                MASK.into()
            } else {
                clip(&value, 512)
            };
            (key.into_owned(), value)
        })
        .collect();
    parsed.set_query(None);
    if !pairs.is_empty() {
        parsed.query_pairs_mut().extend_pairs(pairs);
    }
    clip(
        if relative {
            &parsed.as_str()["http://request.invalid".len()..]
        } else {
            parsed.as_str()
        },
        4096,
    )
}

pub fn redact(value: &Value) -> Value {
    fn walk(value: &Value, depth: usize) -> Value {
        if depth > 6 {
            return json!("[depth limit]");
        }
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .take(32)
                    .map(|(key, value)| {
                        let value = if sensitive(key) {
                            json!(MASK)
                        } else if key.to_ascii_lowercase().contains("url") && value.is_string() {
                            json!(url(value.as_str().unwrap()))
                        } else {
                            walk(value, depth + 1)
                        };
                        (key.clone(), value)
                    })
                    .collect(),
            ),
            Value::Array(items) => {
                Value::Array(items.iter().take(16).map(|v| walk(v, depth + 1)).collect())
            }
            Value::String(text) if text.starts_with("http://") || text.starts_with("https://") => {
                json!(url(text))
            }
            Value::String(text) => {
                if text.len() <= MAX_BODY
                    && let Ok(nested) = serde_json::from_str::<Value>(text)
                    && (nested.is_object() || nested.is_array())
                {
                    return walk(&nested, depth + 1);
                }
                json!(clip(text, 512))
            }
            _ => value.clone(),
        }
    }
    walk(value, 0)
}

fn preview(value: &Value) -> String {
    let mut data = redact(value);
    let text = data.to_string();
    if text.len() <= 4096 {
        return text;
    }
    // Cutting serialized JSON in the middle would turn the entire preview into a string.
    if let Some(fields) = data.as_object_mut() {
        fields.retain(|_, v| !v.is_object() && !v.is_array());
        fields.insert("truncated".into(), Value::Bool(true));
        let summary = data.to_string();
        if summary.len() <= 4096 {
            return summary;
        }
    }
    json!({"truncated":true,"bytes":text.len()}).to_string()
}

pub fn form(raw: &str) -> Value {
    let Ok(parsed) = Url::parse(&format!("http://request.invalid/?{raw}")) else {
        return json!("[invalid form]");
    };
    Value::Array(
        parsed
            .query_pairs()
            .take(64)
            .map(|(key, value)| {
                let data = if sensitive(&key) {
                    json!(MASK)
                } else {
                    redact(&json!(value))
                };
                json!({"name": key, "value": data})
            })
            .collect(),
    )
}

fn headers(values: &HeaderMap) -> Value {
    Value::Object(
        values
            .iter()
            .filter_map(|(key, value)| {
                let text = value.to_str().unwrap_or("[binary header]");
                let value = match key.as_str() {
                    "referer" | "location" => url(text),
                    "host" | "content-type" | "content-length" | "content-range" | "range"
                    | "user-agent" | "accept" | "accept-ranges" | "x-router" => clip(text, 512),
                    _ if sensitive(key.as_str()) => MASK.into(),
                    _ => return None,
                };
                Some((key.to_string(), json!(value)))
            })
            .take(32)
            .collect(),
    )
}

fn body(bytes: &[u8], content_type: &str) -> Value {
    if bytes.len() > MAX_BODY {
        return json!({"bytes": bytes.len(), "omitted": "large body"});
    }
    if let Ok(value) = serde_json::from_slice(bytes) {
        return redact(&value);
    }
    if content_type.starts_with("application/x-www-form-urlencoded") {
        return form(&String::from_utf8_lossy(bytes));
    }
    if let Ok(text) = std::str::from_utf8(bytes)
        && (text.starts_with("http://") || text.starts_with("https://"))
    {
        return json!(url(text.trim()));
    }
    json!({"bytes": bytes.len(), "content_type": content_type, "omitted": "non-JSON body"})
}

#[derive(Clone)]
struct JsonPreview(Arc<str>);

// 只共享响应体和脱敏预览。每个请求各自生成响应头和请求 ID。
#[derive(Clone)]
pub(crate) struct JsonResponse {
    body: Bytes,
    preview: Option<JsonPreview>,
}

impl JsonResponse {
    pub(crate) fn new(mut value: Value) -> Self {
        let body = Bytes::from(value.to_string());
        let preview = tracing::enabled!(tracing::Level::DEBUG).then(|| {
            // Only localize the response envelope in the log preview.
            if value.get("message").and_then(Value::as_str) == Some("成功") {
                value["message"] = json!("OK");
            }
            JsonPreview(preview(&value).into())
        });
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

#[derive(Clone)]
pub(crate) struct LoginLog {
    pub action: String,
    pub outcome: String,
}

// Local interpretation is separate from the upstream response logged at the HTTP boundary.
#[derive(Default)]
pub(crate) struct CheckDetails {
    pub upstream_status: Option<u16>,
    pub code: Option<i64>,
    pub request_code: Option<i64>,
    pub request_subcode: Option<i64>,
    pub uin_matches: Option<bool>,
    pub retry_after_secs: Option<u64>,
    pub reason: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct CacheLog(&'static str);

pub(crate) fn cache_response(value: impl IntoResponse, cache: &'static str) -> Response {
    // Cache outcomes belong to the individual HTTP response, never the shared value.
    let mut response = value.into_response();
    if tracing::enabled!(tracing::Level::DEBUG) {
        response.extensions_mut().insert(CacheLog(cache));
    }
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
            let target = url(&request.uri().to_string());
            // Emit one access record when the response is ready, including debug details there.
            let debug = tracing::enabled!(tracing::Level::DEBUG);
            let request_headers = debug.then(|| headers(request.headers()).to_string());
            let mut response = next.run(request).await;
            if (response.status().is_client_error() || response.status().is_server_error())
                && response.extensions().get::<ApiError>().is_none()
            {
                let old_headers = response.headers().clone();
                let status = response.status();
                response = ApiError::new(status, status.canonical_reason().unwrap_or("请求失败"))
                    .into_response();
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
            let cache = response.extensions().get::<CacheLog>().map(|v| v.0);
            let response_headers = debug.then(|| headers(response.headers()).to_string());
            if status >= 400 {
                let reason = response.extensions().get::<ApiError>().map(error_reason);
                tracing::error!(
                    method = method.as_str(),
                    path = target.as_str(),
                    status,
                    elapsed_ms,
                    error = reason.as_deref(),
                    cache,
                    request_headers = request_headers.as_deref(),
                    response_headers = response_headers.as_deref()
                );
            } else {
                let login = response.extensions().get::<LoginLog>();
                let body = response
                    .extensions()
                    .get::<JsonPreview>()
                    .map(|p| p.0.as_ref());
                tracing::info!(
                    method = method.as_str(),
                    path = target.as_str(),
                    status,
                    elapsed_ms,
                    action = login.map(|v| v.action.as_str()),
                    result = login.map(|v| v.outcome.as_str()),
                    cache,
                    request_headers = request_headers.as_deref(),
                    response_headers = response_headers.as_deref(),
                    body
                );
            }
            response
        })
        .await
}
