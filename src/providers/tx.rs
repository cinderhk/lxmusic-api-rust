use super::{Providers, UpstreamJson, first};
use crate::{
    config::Tencent,
    crypto::tencent_sign,
    error::{ApiError, Result},
    lyrics,
    model::{Lyric, MusicUrl, Quality, SongInfo, duration, singers, string},
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

impl Providers {
    pub(super) fn tx_comm(&self, user: Option<&Tencent>) -> Value {
        let mut comm = json!({"v":14090008,"ct":11,"cv":14090008,"chid":"2005000982",
            "QIMEI":self.config.tx.qimei16,"QIMEI36":self.config.tx.qimei36,"tmeAppID":"qqmusic",
            "format":"json","inCharset":"utf-8","outCharset":"utf-8"});
        if let Some(user) = user.filter(|u| !u.uin.is_empty() && !u.token.is_empty()) {
            comm["qq"] = json!(user.uin);
            comm["authst"] = json!(user.token);
            comm["tmeLoginType"] = json!(if user.token.starts_with("W_X_") { 1 } else { 2 });
        }
        comm
    }

    async fn tx_request(&self, data: Value) -> Result<UpstreamJson> {
        let payload = data.to_string();
        let sign = tencent_sign(&payload);
        let request = self
            .request(Method::POST, "https://u.y.qq.com/cgi-bin/musics.fcg")?
            .query(&[("sign", sign)])
            .header("Content-Type", "application/json")
            .body(payload);
        let body = if data["comm"].get("authst").is_some() {
            self.account_json(request).await?
        } else {
            self.json(request).await?
        };
        if body["code"] != 0 {
            return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &body));
        }
        Ok(body)
    }

    async fn tx_track(&self, id: &str) -> Result<UpstreamJson> {
        let req = if id.bytes().all(|v| v.is_ascii_digit()) {
            let id = id
                .parse::<u64>()
                .map_err(|_| ApiError::bad("QQ 数字 ID 超出范围"))?;
            json!({"module":"music.trackInfo.UniformRuleCtrl","method":"CgiGetTrackInfo","param":{"types":[1],"ids":[id],"ctx":0}})
        } else {
            json!({"module":"music.pf_song_detail_svr","method":"get_song_detail_yqq","param":{"song_type":0,"song_mid":id}})
        };
        let b = self
            .tx_request(json!({"comm":self.tx_comm(None),"req":req}))
            .await?;
        if b["req"]["code"] != 0 {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        b.into_item(&["/req/data/track_info", "/req/data/tracks/0"])
    }

    pub(super) async fn tx_info(&self, id: &str) -> Result<SongInfo> {
        let i = self.tx_track(id).await?;
        let album_mid = string(&i["album"]["mid"]);
        Ok(SongInfo {
            song_id: i["id"].clone(),
            song_name: format!("{}{}", string(&i["title"]), string(&i["subtitle"])),
            artist_name: singers(&i["singer"]),
            album_name: format!(
                "{}{}",
                string(&i["album"]["title"]),
                string(&i["album"]["subtitle"])
            ),
            album_id: i["album"]["id"].clone(),
            duration: i["interval"].as_f64().and_then(duration),
            cover_url: (!album_mid.is_empty()).then(|| {
                format!("https://y.gtimg.cn/music/photo_new/T002R500x500M000{album_mid}.jpg")
            }),
            kg: None,
            qq: Some(
                json!({"songMid":i["mid"],"mediaMid":i["file"]["media_mid"],"albumMid":album_mid}),
            ),
        })
    }

    pub(super) async fn tx_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        let (mid, media) = {
            let track = self.tx_track(id).await?;
            let mid = string(&track["mid"]);
            let media = string(&track["file"]["media_mid"]);
            if mid.is_empty() || media.is_empty() {
                return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &track));
            }
            (mid, media)
        };
        let user = &self.config.tx;
        let (prefix, ext) = match quality {
            Quality::K128 => ("M500", "mp3"),
            Quality::K320 => ("M800", "mp3"),
            Quality::Flac => ("F000", "flac"),
            Quality::Hires => ("RS01", "flac"),
        };
        let b = self.tx_request(json!({
            "comm": self.tx_comm(Some(user)),
            "request": {
                "module": "music.vkey.GetVkey", "method": "UrlGetVkey",
                "param": {
                    "guid": "lxmusicrust", "uin": if user.uin.is_empty() { "0" } else { &user.uin },
                    "downloadfrom": 1, "ctx": 1, "referer": "y.qq.com", "scene": 0,
                    "songtype": [1], "songmid": [mid], "filename": [format!("{prefix}{media}.{ext}")]
                }
            }
        })).await?;
        let data = first(&b, "/request/data")?;
        let purl = string(&data["midurlinfo"][0]["purl"]);
        if b["request"]["code"] != 0 || purl.is_empty() {
            tracing::debug!(
                platform = "tx",
                request_code = b["request"]["code"].as_i64(),
                result = data["midurlinfo"][0]["result"].as_i64(),
                missing_url = purl.is_empty(),
                "Playback URL unavailable"
            );
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let base = data["sip"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .find(|s| s.starts_with("https://"))
            })
            .unwrap_or("https://ws.stream.qqmusic.qq.com/");
        let url = reqwest::Url::parse(base)
            .and_then(|u| u.join(&purl))
            .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
        MusicUrl::new(url.to_string(), quality).map_err(|error| error.with_upstream(&b))
    }

    pub(super) async fn tx_lyric(&self, id: &str) -> Result<Lyric> {
        let song_id = self.tx_track(id).await?["id"].clone();
        let b = self
            .tx_request(json!({
                "comm": self.tx_comm(None),
                "req": {
                    "method": "GetPlayLyricInfo", "module": "music.musichallSong.PlayLyricInfo",
                    "param": {
                        "format": "json", "crypt": 1, "ct": 19, "cv": 1873, "interval": 0,
                        "lrc_t": 0, "qrc": 1, "qrc_t": 0, "roma": 1, "roma_t": 0,
                        "songID": song_id, "trans": 1, "trans_t": 0, "type": -1
                    }
                }
            }))
            .await?;
        if b["req"]["code"] != 0 {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let data = first(&b, "/req/data")?;
        let mut result = lyrics::word_timed(
            &lyrics::qrc_decode(&string(&data["lyric"]))
                .map_err(|error| error.with_upstream(&b))?,
        );
        for (field, target) in [("trans", &mut result.trans), ("roma", &mut result.roma)] {
            let text = string(&data[field]);
            if !text.is_empty() {
                *target = Some(
                    lyrics::word_timed(
                        &lyrics::qrc_decode(&text).map_err(|error| error.with_upstream(&b))?,
                    )
                    .lyric,
                );
            }
        }
        Ok(result)
    }
}
