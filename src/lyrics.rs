use crate::{
    error::{ApiError, Result},
    model::Lyric,
};
use regex::{Captures, Regex};
use std::{fmt::Write, io::Read, sync::LazyLock};

static WORD_TIMING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(-?\d+),(-?\d+)(?:,-?\d+)?>").unwrap());

pub fn inflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut output)
        .map_err(|err| ApiError::upstream("歌词解压失败").caused_by(&err))?;
    if output.len() > 2 * 1024 * 1024 {
        return Err(ApiError::upstream("歌词解压超过大小限制"));
    }
    Ok(output)
}
pub fn timestamp(ms: u64) -> String {
    format!(
        "[{:02}:{:02}.{:03}]",
        ms / 60000,
        (ms / 1000) % 60,
        ms % 1000
    )
}

pub fn word_timed(text: &str) -> Lyric {
    // 网易 YRC、QQ QRC：逐字时间是绝对毫秒，LX 要求相对行起点。
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d+),\d+\]").unwrap());
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\((\d+),(\d+)(?:,\d+)?\)").unwrap());
    let text = text
        .split("LyricContent=\"")
        .nth(1)
        .map(|s| s.split("\"/>").next().unwrap_or(s))
        .unwrap_or(text);
    let mut lyric = String::new();
    let mut chase = String::new();
    for line in text.lines().map(str::trim).filter(|s| s.starts_with('[')) {
        if !lyric.is_empty() {
            lyric.push('\n');
        }
        let Some(c) = LINE.captures(line) else {
            lyric.push_str(line);
            continue;
        };
        if !chase.is_empty() {
            chase.push('\n');
        }
        let start = c[1].parse::<u64>().unwrap_or_default();
        let time = timestamp(start);
        lyric.push_str(&time);
        chase.push_str(&time);
        let words = &line[c[0].len()..];
        let mut offset = 0;
        for word in WORD.captures_iter(words) {
            let span = word.get(0).unwrap();
            let text = &words[offset..span.start()];
            lyric.push_str(text);
            chase.push_str(text);
            let word_start = word[1].parse::<u64>().unwrap_or(start);
            write!(chase, "<{},{}>", word_start.saturating_sub(start), &word[2]).unwrap();
            offset = span.end();
        }
        lyric.push_str(&words[offset..]);
        chase.push_str(&words[offset..]);
    }
    Lyric {
        lyric,
        chase: (!chase.is_empty()).then_some(chase),
        ..Default::default()
    }
}

pub fn krc(text: &str) -> Lyric {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\[(\d+),\d+\]").unwrap());
    static LANGUAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\[language:[^\]]*\]\r?\n?").unwrap());
    let cleaned = LANGUAGE.replace_all(text, "");
    let chase = LINE.replace_all(&cleaned, |c: &Captures<'_>| {
        timestamp(c[1].parse().unwrap_or_default())
    });
    let chase = WORD_TIMING.replace_all(&chase, "<$1,$2>").into_owned();
    Lyric {
        lyric: WORD_TIMING.replace_all(&chase, "").into_owned(),
        chase: Some(chase),
        ..Default::default()
    }
}

pub fn kuwo(text: &str) -> Lyric {
    Lyric {
        lyric: WORD_TIMING.replace_all(text, "").into_owned(),
        chase: Some(text.to_owned()),
        ..Default::default()
    }
}

pub fn qrc_decode(text: &str) -> Result<String> {
    if text.is_empty() {
        return Ok(String::new());
    }
    let mut data =
        hex::decode(text).map_err(|err| ApiError::upstream("QQ 歌词编码无效").caused_by(&err))?;
    // 部分短歌词直接返回 zlib；其余使用 Triple DES ECB 后解压。
    if let Ok(result) = inflate(&data) {
        return String::from_utf8(result)
            .map_err(|err| ApiError::upstream("QQ 歌词编码无效").caused_by(&err));
    }
    if data.len() % 8 != 0 {
        return Err(ApiError::upstream("QQ 歌词加密块不完整"));
    }
    use crate::qrc_des::{DESMode, QrcDes};
    QrcDes::new(b"!@#)(NHL", DESMode::Decrypt).transform_bytes(&mut data)?;
    QrcDes::new(b"123ZXC!@", DESMode::Encrypt).transform_bytes(&mut data)?;
    QrcDes::new(b"!@#)(*$%", DESMode::Decrypt).transform_bytes(&mut data)?;
    String::from_utf8(inflate(&data)?)
        .map_err(|err| ApiError::upstream("QQ 歌词编码无效").caused_by(&err))
}
