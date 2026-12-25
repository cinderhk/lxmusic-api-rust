//! Structured service logs. HTTP responses and log data have separate representations.
mod access;
mod account;
mod json_lines;
mod sanitize;
pub(crate) mod sdk;
mod source;
pub(crate) mod upstream;

pub(crate) use access::{JsonResponse, LoginResult, RequestFields, cache_response};
pub use access::{json, request};
pub(crate) use account::{AccountTask, CheckDetails};
pub use json_lines::JsonLines;
pub(crate) use sanitize::origin;
pub use sanitize::{form, redact, url};
pub(crate) use source::UpstreamLog;
pub use upstream::fetch;
