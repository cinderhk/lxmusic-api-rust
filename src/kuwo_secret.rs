//! Native port of the generateSecret.js supplied by the user.
//! This WWW header algorithm is separate from mobi.s kwDES audio signing.
use crate::error::{ApiError, Result};

fn parse_js_int(text: &str) -> f64 {
    let text = text.trim_start();
    let (negative, rest) = if let Some(s) = text.strip_prefix('-') {
        (true, s)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    let len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return f64::NAN;
    }
    let value = rest[..len].parse::<f64>().unwrap_or(f64::INFINITY);
    if negative { -value } else { value }
}

pub fn generate_secret(value: &str, cookie_key: &str) -> Result<String> {
    let mut bytes = [0; 4];
    getrandom::getrandom(&mut bytes).map_err(|_| ApiError::upstream("无法生成 Secret 随机值"))?;
    generate_secret_with_salt(value, cookie_key, u32::from_le_bytes(bytes) % 100_000_000)
}

pub fn generate_secret_with_salt(value: &str, cookie_key: &str, salt: u32) -> Result<String> {
    let key: Vec<u16> = cookie_key.encode_utf16().collect();
    if key.is_empty()
        || key.len() > 1024
        || value.encode_utf16().count() > 4096
        || salt >= 100_000_000
    {
        return Err(ApiError::bad("Secret 输入或随机值无效"));
    }
    let mut n = key.iter().map(u16::to_string).collect::<String>();
    let r = n.len() / 5;
    let selected = (1..=5)
        .filter_map(|i| n.as_bytes().get(i * r).copied())
        .map(char::from)
        .collect::<String>();
    let o = parse_js_int(&selected);
    if o < 2.0 {
        return Err(ApiError::bad("Secret key 无效"));
    }
    let l = key.len().div_ceil(2) as f64;
    let c = 2147483647.0;
    n.push_str(&salt.to_string());
    let mut buffer = ryu_js::Buffer::new();
    while n.len() > 10 {
        let sum = parse_js_int(&n[..10]) + parse_js_int(&n[10..]);
        n = buffer.format(sum).to_owned();
    }
    let initial = n.parse::<f64>().unwrap_or(f64::NAN);
    let mut number = (o * initial + l) % c;
    let mut out = String::new();
    use std::fmt::Write;
    for unit in value.encode_utf16() {
        // JS bitwise XOR uses ToInt32; a NaN mask is converted to zero.
        let mask = ((number / c) * 255.0).floor() as u32;
        let encoded = u32::from(unit) ^ mask;
        write!(&mut out, "{encoded:02x}").unwrap();
        number = (o * number + l) % c;
    }
    write!(&mut out, "{salt:08x}").unwrap();
    Ok(out)
}
