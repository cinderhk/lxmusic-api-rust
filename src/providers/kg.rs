use super::{Providers, epoch, first};
use crate::{
    crypto::{kugou_sign, md5_hex},
    error::{ApiError, Result},
    lyrics,
    model::{Lyric, MusicUrl, Quality, SongInfo, duration, string},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::collections::BTreeMap;

impl Providers {
    async fn kg_track(&self, id: &str) -> Result<Value> {
        let request = self
            .request(
                Method::POST,
                "https://gateway.kugou.com/v3/album_audio/audio",
            )?
            .header("x-router", "kmr.service.kugou.com")
            .header("KG-THash", "13a3164")
            .header("KG-RC", "1")
            .header("KG-Fake", "0")
            .header("KG-RF", "00869891")
            .header(
                "User-Agent",
                "Android712-AndroidPhone-11451-376-0-FeeCacheUpdate-wifi",
            )
            .json(&json!({
                "area_code": "1", "show_privilege": "1", "show_album_info": "1", "is_publish": "",
                "appid": 1005, "clientver": 11451, "mid": self.config.kg.mid, "dfid": "-",
                "clienttime": epoch(), "key": "OIlwlieks28dk2k092lksi2UIkp", "data": [{"hash": id}]
            }));
        let b = self.json(request).await?;
        Ok(b.into_item(&["/data/0/0"])?.value)
    }

    pub(super) async fn kg_info(&self, id: &str) -> Result<SongInfo> {
        let d = self.kg_track(id).await?;
        Ok(SongInfo {
            song_id: d["audio_id"].clone(),
            song_name: string(&d["ori_audio_name"]),
            artist_name: string(&d["author_name"]),
            album_name: string(&d["album_info"]["album_name"]),
            album_id: d["album_info"]["album_id"].clone(),
            duration: d["audio_info"]["timelength"]
                .as_f64()
                .and_then(|v| duration(v / 1000.0)),
            cover_url: d["album_info"]["sizable_cover"]
                .as_str()
                .map(|s| s.replace("{size}", "500")),
            kg: Some(json!({"hash":d["audio_info"]["hash"],"albumAudioId":d["album_audio_id"]})),
            qq: None,
        })
    }

    pub(super) async fn kg_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        let info = self.kg_track(id).await?;
        let user = &self.config.kg;
        let uid = if user.userid.is_empty() {
            "0"
        } else {
            &user.userid
        };
        let q = match quality {
            Quality::K128 => "128",
            Quality::K320 => "320",
            Quality::Flac => "flac",
            Quality::Hires => "high",
        };
        let key = md5_hex(format!(
            "{id}57ae12eb6890223e355ccfcb74edf70d1005{}{uid}",
            self.config.kg.mid
        ));
        let mut params: BTreeMap<String, String> = [
            ("album_id", string(&info["album_info"]["album_id"])),
            ("userid", uid.into()),
            ("area_code", "1".into()),
            ("hash", id.into()),
            ("mid", self.config.kg.mid.clone()),
            ("appid", "1005".into()),
            ("ssa_flag", "is_fromtrack".into()),
            ("clientver", "20349".into()),
            ("token", user.token.clone()),
            ("album_audio_id", string(&info["album_audio_id"])),
            ("behavior", "play".into()),
            ("clienttime", epoch().to_string()),
            ("pid", "2".into()),
            ("key", key),
            ("quality", q.into()),
            ("version", "20349".into()),
            ("dfid", "-".into()),
            ("pidversion", "3001".into()),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v))
        .collect();
        params.insert("signature".into(), kugou_sign(&params));
        let b = self
            .account_json(
                self.request(Method::GET, "https://tracker.kugou.com/v5/url")?
                    .query(&params)
                    .header(
                        "User-Agent",
                        "Android12-AndroidCar-20089-46-0-NetMusic-wifi",
                    )
                    .header("KG-THash", "255d751")
                    .header("KG-Rec", "1")
                    .header("KG-RC", "1"),
            )
            .await?;
        let url = b["url"]
            .as_array()
            .and_then(|v| v.first())
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &b))?;
        if b["is_free_part"].as_bool() == Some(true) || b["is_free_part"] == 1 {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        MusicUrl::new(url, quality).map_err(|error| error.with_upstream(&b))
    }

    pub(super) async fn kg_lyric(&self, id: &str) -> Result<Lyric> {
        let info = self.kg_track(id).await?;
        let name = string(&info["songname"]);
        let time = (info["audio_info"]["timelength"]
            .as_u64()
            .unwrap_or_default()
            / 1000)
            .to_string();
        let b = self
            .json(
                self.request(Method::GET, "https://lyrics.kugou.com/search")?
                    .query(&[
                        ("ver", "1"),
                        ("man", "yes"),
                        ("client", "pc"),
                        ("keyword", &name),
                        ("hash", id),
                        ("timelength", &time),
                    ]),
            )
            .await?;
        let item = first(&b, "/candidates/0")?;
        let b = self
            .json(
                self.request(Method::GET, "https://lyrics.kugou.com/download")?
                    .query(&[
                        ("ver", "1"),
                        ("client", "pc"),
                        ("id", &string(&item["id"])),
                        ("accesskey", &string(&item["accesskey"])),
                    ]),
            )
            .await?;
        let content = b["content"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
        let mut data = STANDARD
            .decode(content)
            .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
        if !data.starts_with(b"krc1") {
            return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &b));
        }
        let key = [
            64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
        ];
        for (i, byte) in data[4..].iter_mut().enumerate() {
            *byte ^= key[i % key.len()];
        }
        let text = String::from_utf8(
            lyrics::inflate(&data[4..]).map_err(|error| error.with_upstream(&b))?,
        )
        .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &b))?;
        Ok(lyrics::krc(&text))
    }
}
