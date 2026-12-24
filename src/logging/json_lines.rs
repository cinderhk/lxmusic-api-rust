use crate::request_context::RequestContext;
use serde::{Serialize, Serializer, ser::SerializeMap};
use serde_json::value::RawValue;
use std::{borrow::Cow, fmt, io};
use time::OffsetDateTime;
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, format::Writer};

pub struct JsonLines;

impl JsonLines {
    fn timestamp() -> String {
        let now = OffsetDateTime::now_utc();
        format!(
            "{}T{:02}:{:02}:{:02}.{:03}Z",
            now.date(),
            now.hour(),
            now.minute(),
            now.second(),
            now.millisecond()
        )
    }

    // Configuration errors can occur before tracing has been initialized.
    pub fn fatal(error: &dyn std::error::Error) -> serde_json::Value {
        serde_json::json!({"ts": Self::timestamp(), "level": "ERROR", "error": error.to_string()})
    }

    // This one-time startup notice bypasses the regular log queue and level filter.
    pub fn initial_admin_key(key: &str) -> serde_json::Value {
        serde_json::json!({
            "ts": Self::timestamp(), "level": "INFO",
            "message": "Initial admin key. Save it now. It will not be shown again.",
            "admin_key": key
        })
    }
}

// Stream into tracing's per-event buffer, including large raw upstream responses.
struct JsonWriter<'a>(Writer<'a>);

impl io::Write for JsonWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
        self.0.write_str(text).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Fields<M> {
    map: M,
    result: fmt::Result,
}

// Keep duplicate keys and numeric precision. Only remove optional JSON escapes.
fn inline_json(value: &str) -> Option<Cow<'_, RawValue>> {
    let raw = serde_json::from_str::<&RawValue>(value).ok()?;
    let text = raw.get();
    // Some endpoints wrap an entire JSON object or array in a JSON string.
    if text.starts_with('"')
        && let Ok(inner) = serde_json::from_str::<String>(text)
        && inner.trim_start().starts_with(['{', '['])
        && let Ok(object) = RawValue::from_string(inner)
    {
        return Some(Cow::Owned(single_line(object.get())?));
    }
    if !text.contains(['\r', '\n']) && !text.contains("\\/") {
        return Some(Cow::Borrowed(raw));
    }
    single_line(text).map(Cow::Owned)
}

fn single_line(text: &str) -> Option<Box<RawValue>> {
    let mut line = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\n' | '\r' => continue,
            '\\' => {
                // Consume each escape as a pair so a literal backslash before / survives.
                let escaped = chars.next()?;
                if escaped != '/' {
                    line.push('\\');
                }
                line.push(escaped);
            }
            _ => line.push(ch),
        }
    }
    RawValue::from_string(line).ok()
}

impl<M: SerializeMap> Fields<M> {
    fn entry(&mut self, key: &str, value: impl Serialize) {
        if self.result.is_ok() {
            self.result = self
                .map
                .serialize_entry(key, &value)
                .map_err(|_| fmt::Error);
        }
    }
}

impl<M: SerializeMap> Visit for Fields<M> {
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.entry(field.name(), value);
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.entry(field.name(), value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.entry(field.name(), value);
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        if field.name() == "elapsed_ms" {
            self.entry("ms", (value * 100.0).round() / 100.0);
        } else {
            self.entry(field.name(), value);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if matches!(
            field.name(),
            "raw"
                | "sdk_envelope"
                | "request_headers"
                | "response_headers"
                | "headers"
                | "params"
                | "body"
                | "sources"
                | "pending"
                | "changes"
        ) && let Some(json) = inline_json(value)
        {
            self.entry(field.name(), json.as_ref());
        } else {
            self.entry(field.name(), value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
}

impl<S, N> FormatEvent<S, N> for JsonLines
where
    S: Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _: &FmtContext<'_, S, N>,
        mut out: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut serializer = serde_json::Serializer::new(JsonWriter(out.by_ref()));
        let mut fields = Fields {
            map: serializer.serialize_map(None).map_err(|_| fmt::Error)?,
            result: Ok(()),
        };
        fields.entry("ts", Self::timestamp());
        fields.entry("level", event.metadata().level().as_str());
        if let Some(context) = RequestContext::capture() {
            fields.entry("request_id", context.request_id());
        }
        event.record(&mut fields);
        fields.result?;
        fields.map.end().map_err(|_| fmt::Error)?;
        out.write_str("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::inline_json;

    #[test]
    fn upstream_json_preserves_numbers_and_duplicate_keys() {
        let input = r#"{"id":123456789012345678901,"code":0,"code":1}"#;
        let raw = inline_json(input).unwrap();
        assert_eq!(serde_json::to_string(raw.as_ref()).unwrap(), input);
    }

    #[test]
    fn multiline_json_keeps_escaped_newlines() {
        let raw = inline_json("[\r\n\"line\\nbreak\",\n42\r]").unwrap();
        assert_eq!(raw.get(), r#"["line\nbreak",42]"#);
    }

    #[test]
    fn plain_text_and_multiple_documents_fall_back_to_strings() {
        for text in ["Bad Gateway", "{\"code\":", "{}\n{}", ""] {
            assert!(inline_json(text).is_none());
        }
    }
}
