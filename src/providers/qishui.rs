use super::{Providers, UpstreamJson, first};
use crate::{
    error::{ApiError, Result},
    lyrics,
    model::{Lyric, MusicUrl, Quality, SongInfo, duration, singers, string},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, StatusCode};
use serde_json::Value;
use std::borrow::Cow;

impl Providers {
    async fn qishui_track(&self, id: &str) -> Result<UpstreamJson> {
        let c = &self.config.qishui;
        let pc = !c.cookie.is_empty();
        let target = if pc {
            "https://api.qishui.com/luna/pc/track_v2"
        } else {
            "https://beta-luna.douyin.com/luna/h5/seo_track"
        };
        let mut r = self.request(Method::GET, target)?
            .query(&[
                ("track_id", id),
                ("device_platform", if pc { "windows" } else { "web" }),
            ])
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36")
            .header("Referer", "https://music.douyin.com/");
        if pc {
            r = r.header("Cookie", &c.cookie).query(&[
                ("aid", "386088"),
                ("app_name", "luna_pc"),
                ("version_code", "3000000"),
                ("device_id", &c.device_id),
                ("iid", &c.install_id),
                ("media_type", "track"),
            ]);
        }
        if !c.x_helios.is_empty() {
            r = r.header("x-helios", &c.x_helios);
        }
        if !c.x_medusa.is_empty() {
            r = r.header("x-medusa", &c.x_medusa);
        }
        let b = self.account_json(r).await?;
        if ["status_code", "code", "error_code"]
            .iter()
            .any(|key| b.get(key).is_some_and(|v| v != 0 && v != "0"))
        {
            return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &b));
        }
        Ok(b)
    }

    pub(super) async fn qishui_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        if quality != Quality::K128 {
            return Err(ApiError::bad("汽水当前使用平台标准音质，仅支持 128k 档位"));
        }
        let b = self.qishui_track(id).await?;
        let player = b
            .get("track_player")
            .or_else(|| b.pointer("/data/track_player"))
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &b))?;
        let info;
        let (model, model_response) = match &player["video_model"] {
            Value::String(s) => {
                let model = serde_json::from_str::<Value>(s)
                    .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
                (Cow::Owned(model), &b)
            }
            model @ Value::Object(_) => (Cow::Borrowed(model), &b),
            _ => {
                let url = player["url_player_info"]
                    .as_str()
                    .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &b))?;
                let parsed = reqwest::Url::parse(url)
                    .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
                let host = parsed.host_str().unwrap_or("");
                if parsed.scheme() != "https" || !host_allowed(host) {
                    return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &b));
                }
                info = self.json(self.request(Method::GET, url)?).await?;
                let i = first(&info, "/Result/Data/PlayInfoList/0")?;
                let model = serde_json::json!({"video_list":[{
                    "main_url": i["MainPlayUrl"].as_str().or_else(|| i["BackupPlayUrl"].as_str()),
                    "spade_a": find_spade(i, 0),
                    "encrypt": i["Encrypt"].as_bool().unwrap_or(false)
                }]});
                (Cow::Owned(model), &info)
            }
        };
        let item = model["video_list"]
            .as_array()
            .and_then(|a| a.first())
            .or_else(|| {
                model["video_list"]
                    .as_object()
                    .and_then(|a| a.values().next())
            })
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, model_response))?;
        let track = b
            .get("track")
            .or_else(|| b.pointer("/seo_track/track"))
            .or_else(|| b.pointer("/data/track"));
        let is_trial = player["is_preview"].as_bool() == Some(true)
            || player["is_trial"].as_bool() == Some(true)
            || track
                .and_then(|t| t["duration_ms"].as_f64())
                .zip(model["video_duration"].as_f64())
                .is_some_and(|(full_ms, stream_secs)| full_ms > stream_secs * 1000.0 + 2000.0)
            || track.is_some_and(|t| t["label_info"]["only_vip_playable"] == true)
                && self.config.qishui.cookie.is_empty();
        if is_trial {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let raw = item["main_url"]
            .as_str()
            .or_else(|| item["backup_url"].as_str())
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, model_response))?;
        let mut url = if raw.starts_with("https://") || raw.starts_with("http://") {
            raw.to_owned()
        } else {
            String::from_utf8(
                STANDARD
                    .decode(raw)
                    .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, model_response))?,
            )
            .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, model_response))?
        };
        let spade = item["spade_a"]
            .as_str()
            .or_else(|| model["spade_a"].as_str())
            .or_else(|| player["spade_a"].as_str());
        if let Some(spade) = spade.filter(|s| !s.is_empty()) {
            url = self
                .media
                .register_qishui(&url, spade)
                .await
                .map_err(|error| error.with_upstream(model_response))?;
        } else if item["encrypt"] == true
            || item["encrypt"] == 1
            || model["encrypt"] == true
            || model["encrypt"] == 1
        {
            return Err(ApiError::platform(StatusCode::BAD_GATEWAY, model_response));
        }
        MusicUrl::new(url, quality).map_err(|error| error.with_upstream(model_response))
    }

    pub(super) async fn qishui_info(&self, id: &str) -> Result<SongInfo> {
        let b = self.qishui_track(id).await?;
        let i = b
            .get("track")
            .or_else(|| b.pointer("/seo_track/track"))
            .or_else(|| b.pointer("/data/track"))
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &b))?;
        let cover = i["album"]["url_cover"]["urls"][0]
            .as_str()
            .map(str::to_owned);
        Ok(SongInfo {
            song_id: Value::String(id.into()),
            song_name: string(&i["name"]),
            artist_name: singers(&i["artists"]),
            album_name: string(&i["album"]["name"]),
            album_id: i["album"]["id"].clone(),
            duration: i["duration_ms"]
                .as_f64()
                .and_then(|ms| duration(ms / 1000.0)),
            cover_url: cover,
            kg: None,
            qq: None,
        })
    }

    pub(super) async fn qishui_lyric(&self, id: &str) -> Result<Lyric> {
        let lyric = self
            .qishui_track(id)
            .await?
            .into_item(&["/lyric/content", "/data/lyric/content"])?;
        let text = lyric
            .as_str()
            .ok_or_else(|| ApiError::platform(StatusCode::BAD_GATEWAY, &lyric))?;
        Ok(lyrics::krc(text))
    }
}

fn host_allowed(host: &str) -> bool {
    [
        "qishui.com",
        "douyin.com",
        "volcengineapi.com",
        "volcvod.com",
        "bytedanceapi.com",
    ]
    .iter()
    .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")))
}
fn find_spade(value: &Value, depth: usize) -> Option<String> {
    if depth > 8 {
        return None;
    }
    match value {
        Value::Object(map) => {
            for name in ["spade_a", "spadeA"] {
                if let Some(s) = map
                    .get(name)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    return Some(s.into());
                }
            }
            map.values().find_map(|v| find_spade(v, depth + 1))
        }
        Value::Array(a) => a.iter().find_map(|v| find_spade(v, depth + 1)),
        Value::String(s) => {
            let decoded = serde_json::from_str::<Value>(s).ok().or_else(|| {
                STANDARD
                    .decode(s)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
            });
            decoded.and_then(|v| find_spade(&v, depth + 1))
        }
        _ => None,
    }
}
