use axum::http::HeaderMap;
use reqwest::Url;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::{Value, json, value::RawValue};
use std::sync::OnceLock;

const MASK: &str = "***";
pub(super) const MAX_BODY: usize = 65_536;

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
        "nonce",
        "qrcode",
        "sidguard",
        "sidtt",
        "secuparams",
        "redirecturl",
        "musicid",
        "passkey",
        "openid",
        "mobile",
        "email",
        "realname",
        "avatar",
        "nickname",
        "headimg",
        "headurl",
        "profile",
        "userid",
    ]
    .iter()
    .any(|part| key.contains(part))
        || key.ends_with("key")
        || matches!(
            key.as_str(),
            "q" | "q36"
                | "source"
                | "qr"
                | "sid"
                | "did"
                | "mid"
                | "gtk"
                | "params"
                | "authst"
                | "musicu"
                | "user"
                | "userinfo"
                | "myinfo"
                | "me"
                | "nick"
                | "logo"
                | "xrequestuser"
                | "sourcelist"
                | "purl"
                | "mainurl"
                | "backupurl"
                | "mainplayurl"
                | "backupplayurl"
                | "urlplayerinfo"
                | "signingkeys"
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

pub(super) fn safe_text(raw: &str) -> String {
    static URL_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    static FIELD_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    static BEARER_PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    let mut end = raw.len().min(MAX_BODY);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    let text = &raw[..end];
    let bearer = BEARER_PATTERN
        .get_or_init(|| regex::Regex::new(r"(?i)\b(Bearer\s+)[a-z0-9._~+/-]+=*").unwrap());
    let text = bearer.replace_all(text, "$1***");
    if !text.contains([':', '=']) {
        return text.into_owned();
    }
    let urls =
        URL_PATTERN.get_or_init(|| regex::Regex::new(r#"(?i)https?://[^\s\"'<>]+"#).unwrap());
    let text = urls.replace_all(&text, |caps: &regex::Captures<'_>| url(&caps[0]));
    let fields = FIELD_PATTERN.get_or_init(|| {
        regex::Regex::new(r#"(?:\\?["'])?([A-Za-z][A-Za-z0-9_-]*)(?:\\?["'])?\s*[:=]\s*"#).unwrap()
    });
    let mut output = String::new();
    let mut copied = 0;
    for field in fields.captures_iter(&text) {
        let start = field.get(0).unwrap().end();
        if start < copied || !sensitive(&field[1]) {
            continue;
        }
        let tail = &text[start..];
        // A truncated document may end in a private object, an array, or
        // escaped JSON. Its closing delimiter cannot be trusted.
        let end = if tail.starts_with(['{', '[', '\\']) {
            tail.len()
        } else if let Some(quote @ ('"' | '\'')) = tail.chars().next() {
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
    output
}

// Read members in wire order. A Value map would merge duplicate error codes
// and converting an oversized integer to f64 would change its digits.
struct MaskObject(usize);

impl<'de> Visitor<'de> for MaskObject {
    type Value = String;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<String, M::Error> {
        let mut out = String::from("{");
        while let Some((key, value)) = map.next_entry::<String, &'de RawValue>()? {
            if out.len() > 1 {
                out.push(',');
            }
            out.push_str(&json!(&key).to_string());
            out.push(':');
            if sensitive(&key) {
                out.push_str(&json!(MASK).to_string());
            } else {
                let masked =
                    mask_json(value, self.0 + 1).map_err(<M::Error as serde::de::Error>::custom)?;
                out.push_str(&masked);
            }
        }
        out.push('}');
        Ok(out)
    }
}

fn mask_json(value: &RawValue, depth: usize) -> serde_json::Result<String> {
    if depth > 64 {
        return Ok(json!(MASK).to_string());
    }
    let raw = value.get();
    match raw.as_bytes()[0] {
        b'{' => serde_json::Deserializer::from_str(raw).deserialize_map(MaskObject(depth)),
        b'[' => {
            let mut out = String::from("[");
            for item in serde_json::from_str::<Vec<&RawValue>>(raw)? {
                if out.len() > 1 {
                    out.push(',');
                }
                out.push_str(&mask_json(item, depth + 1)?);
            }
            out.push(']');
            Ok(out)
        }
        b'"' => {
            let text: String = serde_json::from_str(raw)?;
            let masked = if text.trim_start().starts_with(['{', '['])
                && let Ok(inner) = serde_json::from_str::<&RawValue>(&text)
            {
                mask_json(inner, depth + 1)?
            } else {
                safe_text(&text)
            };
            if masked == text {
                Ok(raw.to_owned())
            } else {
                serde_json::to_string(&masked)
            }
        }
        _ => Ok(raw.to_owned()),
    }
}

pub(super) fn mask_response(text: &str) -> String {
    serde_json::from_str::<&RawValue>(text)
        .and_then(|value| mask_json(value, 0))
        .unwrap_or_else(|_| safe_text(text))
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
    if !matches!(parsed.scheme(), "http" | "https") {
        return "[invalid URL]".into();
    }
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
            // A provider may introduce new signatures or embed an entire signed URL.
            let named = (relative && key == "source")
                || matches!(
                    key.as_ref(),
                    "songId" | "quality" | "expires" | "rid" | "br" | "format" | "type"
                );
            if !named {
                // In a query without key=value pairs, the key itself can be
                // the whole credential or an opaque, signed payload.
                return (MASK.to_owned(), MASK.to_owned());
            }
            let name = key.into_owned();
            let value = if value.len() <= 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                value.into_owned()
            } else {
                MASK.into()
            };
            (name, value)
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

pub(crate) fn origin(raw: &str) -> String {
    Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .map(|u| u.origin().ascii_serialization())
        .unwrap_or_else(|| "[invalid URL]".into())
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
                            json!(origin(value.as_str().unwrap()))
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
                json!(origin(text))
            }
            Value::String(text) => {
                if text.len() <= MAX_BODY
                    && let Ok(nested) = serde_json::from_str::<Value>(text)
                    && (nested.is_object() || nested.is_array())
                {
                    return walk(&nested, depth + 1);
                }
                json!(clip(&safe_text(text), 512))
            }
            _ => value.clone(),
        }
    }
    walk(value, 0)
}

pub(super) fn preview(value: &Value) -> String {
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

pub(super) fn headers(values: &HeaderMap) -> Value {
    Value::Object(
        values
            .iter()
            .filter_map(|(key, value)| {
                let text = value.to_str().unwrap_or("[binary header]");
                let value = match key.as_str() {
                    "referer" | "location" => origin(text),
                    "host" | "content-type" | "content-length" | "content-range" | "range"
                    | "user-agent" | "accept" | "accept-ranges" | "x-router" => {
                        clip(&safe_text(text), 512)
                    }
                    _ if sensitive(key.as_str()) => MASK.into(),
                    _ => return None,
                };
                Some((key.to_string(), json!(value)))
            })
            .take(32)
            .collect(),
    )
}

pub(super) fn body(bytes: &[u8], content_type: &str) -> Value {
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
        return json!(origin(text.trim()));
    }
    json!({"bytes": bytes.len(), "content_type": content_type, "omitted": "non-JSON body"})
}
