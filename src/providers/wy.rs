use super::{Providers, UpstreamJson, check_quality, first};
use crate::{
    crypto::netease_eapi,
    error::{ApiError, Result},
    lyrics,
    model::{Lyric, MusicUrl, Quality, SongInfo, duration, singers, string},
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

impl Providers {
    async fn wy_request(&self, path: &str, data: Value) -> Result<UpstreamJson> {
        tracing::debug!(platform = "wy", path, params = %crate::logging::redact(&data), "Parameters before encryption");
        let target = format!(
            "https://interface.music.163.com/eapi{}",
            path.strip_prefix("/api").unwrap_or(path)
        );
        let music_u = &self.config.wy.music_u;
        self.account_json(
            self.request(Method::POST, &target)?
                .header("User-Agent", "NeteaseMusic/3.1.16.204365")
                .header(
                    "Cookie",
                    format!("os=pc; appver=3.1.16.204365; MUSIC_U={music_u}"),
                )
                .form(&[("params", netease_eapi(path, &data))]),
        )
        .await
    }

    pub(super) async fn wy_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        let level = match quality {
            Quality::K128 => "standard",
            Quality::K320 => "exhigh",
            Quality::Flac => "lossless",
            Quality::Hires => "hires",
        };
        let body = self
            .wy_request(
                "/api/song/enhance/player/url/v1",
                json!({"ids":json!([id]).to_string(),"level":level,"encodeType":"mp3"}),
            )
            .await?;
        let data = first(&body, "/data/0")?;
        if !data["freeTrialInfo"].is_null() {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &body));
        }
        let url = data["url"]
            .as_str()
            .filter(|url| !url.is_empty())
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &body))?;
        let actual = match data["level"].as_str() {
            Some("standard") => Quality::K128,
            Some("exhigh") => Quality::K320,
            Some("lossless") => Quality::Flac,
            Some("hires") => Quality::Hires,
            _ => {
                return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &body));
            }
        };
        check_quality(actual, quality, &body)?;
        MusicUrl::new(url, actual).map_err(|error| error.with_upstream(&body))
    }

    pub(super) async fn wy_info(&self, id: &str) -> Result<SongInfo> {
        let body = self
            .wy_request(
                "/api/v3/song/detail",
                json!({"c":json!([{"id":id}]).to_string(),"ids":json!([id]).to_string()}),
            )
            .await?;
        let item = first(&body, "/songs/0")?;
        Ok(SongInfo {
            song_id: item["id"].clone(),
            song_name: string(&item["name"]),
            artist_name: singers(&item["ar"]),
            album_name: string(&item["al"]["name"]),
            album_id: item["al"]["id"].clone(),
            duration: item["dt"].as_f64().and_then(|ms| duration(ms / 1000.0)),
            cover_url: item["al"]["picUrl"].as_str().map(str::to_owned),
            kg: None,
            qq: None,
        })
    }

    pub(super) async fn wy_lyric(&self, id: &str) -> Result<Lyric> {
        let b = self
            .wy_request(
                "/api/song/lyric/v1",
                json!({"id":id,"cp":false,"tv":0,"lv":0,"rv":0,"kv":0,"yv":0,"ytv":0,"yrv":0}),
            )
            .await?;
        if b["code"] != 200 {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let yrc = string(&b["yrc"]["lyric"]);
        let mut result = if yrc.is_empty() {
            Lyric {
                lyric: string(&b["lrc"]["lyric"]),
                ..Default::default()
            }
        } else {
            lyrics::word_timed(&yrc)
        };
        result.trans = b["tlyric"]["lyric"].as_str().map(str::to_owned);
        result.roma = b["romalrc"]["lyric"].as_str().map(str::to_owned);
        Ok(result)
    }
}
