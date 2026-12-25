use crate::error::{ApiError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Kw,
    Kg,
    Tx,
    Wy,
    Mg,
    Qishui,
}
impl Source {
    pub const ALL: [Self; 6] = [
        Self::Kw,
        Self::Kg,
        Self::Tx,
        Self::Wy,
        Self::Mg,
        Self::Qishui,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kw => "kw",
            Self::Kg => "kg",
            Self::Tx => "tx",
            Self::Wy => "wy",
            Self::Mg => "mg",
            Self::Qishui => "qishui",
        }
    }
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "kw" => Ok(Self::Kw),
            "kg" => Ok(Self::Kg),
            "tx" => Ok(Self::Tx),
            "wy" => Ok(Self::Wy),
            "mg" => Ok(Self::Mg),
            "qishui" | "qs" => Ok(Self::Qishui),
            _ => Err(ApiError::bad("不支持的 source，可选 kw/kg/tx/wy/mg/qishui")),
        }
    }
    pub fn validate_id(self, id: &str) -> Result<String> {
        let valid = match self {
            Self::Kw | Self::Wy | Self::Qishui => {
                !id.is_empty() && id.len() <= 30 && id.bytes().all(|v| v.is_ascii_digit())
            }
            Self::Kg => id.len() == 32 && id.bytes().all(|v| v.is_ascii_hexdigit()),
            Self::Tx | Self::Mg => {
                !id.is_empty() && id.len() <= 64 && id.bytes().all(|v| v.is_ascii_alphanumeric())
            }
        };
        if !valid {
            return Err(ApiError::bad(
                "songId 格式错误：kw/wy/qishui 为数字，kg 为 32 位 hash，tx/mg 为平台 ID",
            ));
        }
        Ok(if self == Self::Kg {
            id.to_ascii_lowercase()
        } else {
            id.to_owned()
        })
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize)]
pub enum Quality {
    #[serde(rename = "128k")]
    K128,
    #[serde(rename = "320k")]
    K320,
    #[serde(rename = "flac")]
    Flac,
    #[serde(rename = "flac24bit")]
    Hires,
}
impl Quality {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "128k" => Ok(Self::K128),
            "320k" => Ok(Self::K320),
            "flac" => Ok(Self::Flac),
            "flac24bit" | "hires" => Ok(Self::Hires),
            _ => Err(ApiError::bad(
                "不支持的 quality，可选 128k/320k/flac/flac24bit（hires 为别名）",
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::K128 => "128k",
            Self::K320 => "320k",
            Self::Flac => "flac",
            Self::Hires => "flac24bit",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct MusicUrl {
    pub url: String,
    pub quality: Quality,
}
impl MusicUrl {
    pub fn new(url: impl Into<String>, quality: Quality) -> Result<Self> {
        let url = url.into();
        let parsed = reqwest::Url::parse(&url)
            .map_err(|err| ApiError::upstream("本地校验：上游播放地址无效").caused_by(&err))?;
        if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
            return Err(ApiError::upstream(
                "本地校验：上游播放地址不是 HTTP(S) 地址",
            ));
        }
        // 完整保留签名查询串，不截断 ? 后面的鉴权参数。
        Ok(Self { url, quality })
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongInfo {
    pub song_id: Value,
    pub song_name: String,
    pub artist_name: String,
    pub album_name: String,
    pub album_id: Value,
    pub duration: Option<String>,
    pub cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kg: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qq: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Lyric {
    pub lyric: String,
    pub trans: Option<String>,
    pub roma: Option<String>,
    pub chase: Option<String>,
}

pub fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
pub fn singers(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|v| string(&v["name"]))
                .collect::<Vec<_>>()
                .join("、")
        })
        .unwrap_or_default()
}
pub fn duration(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let s = seconds as u64;
    Some(format!("{:02}:{:02}", s / 60, s % 60))
}
