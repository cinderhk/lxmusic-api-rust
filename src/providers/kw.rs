use super::{Providers, check_quality, epoch, first};
use crate::{
    error::{ApiError, Result},
    lyrics,
    model::{Lyric, MusicUrl, Quality, SongInfo, Source, duration, string},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, StatusCode};

impl Providers {
    pub(super) async fn kw_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        let bitrate = match quality {
            Quality::K128 => "128kmp3",
            Quality::K320 => "320kmp3",
            Quality::Flac => "2000kflac",
            Quality::Hires => "4000kflac",
        };
        let source = self
            .pick(Source::Kw, &self.config.kw.source_list)
            .map_or("", String::as_str);
        tracing::debug!(mode = %self.config.kw.request_mode, song_id = id,
            bitrate, has_source = !source.is_empty(), "Kuwo URL parameters");
        let request = self.request(Method::GET, "https://mobi.kuwo.cn/mobi.s")?;
        let request = if self.config.kw.request_mode == "signed" {
            request.query(&[
                ("f", "kuwo"),
                (
                    "q",
                    &crate::kwm::audio_query(&self.config.kw.user, source, id, bitrate, epoch())?,
                ),
            ])
        } else {
            request.query(&[
                ("user", self.config.kw.user.as_str()),
                ("source", source),
                ("type", "convert_url_with_sign"),
                ("br", bitrate),
                (
                    "format",
                    if matches!(quality, Quality::K128 | Quality::K320) {
                        "mp3"
                    } else {
                        "flac"
                    },
                ),
                ("sig", "0"),
                ("rid", id),
                ("network", "WIFI"),
                ("f", "web"),
            ])
        };
        let request = request.header(
            "User-Agent",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36",
        );
        let body = self.json(request).await?;
        if body.get("code").is_some_and(|v| v != 200 && v != "200") {
            return Err(body.error(StatusCode::BAD_GATEWAY));
        }
        let data = body.get("data").filter(|v| v.is_object()).unwrap_or(&body);
        let actual = match data["bitrate"]
            .as_u64()
            .or_else(|| string(&data["bitrate"]).parse().ok())
        {
            Some(128) => Quality::K128,
            Some(320) => Quality::K320,
            Some(2000) => Quality::Flac,
            Some(4000) => Quality::Hires,
            _ => {
                return Err(body.error(StatusCode::BAD_GATEWAY));
            }
        };
        check_quality(actual, quality, &body)?;
        let mut url = data["url"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or_else(|| body["url"].as_str())
            .unwrap_or("")
            .replace('$', "=");
        if data["isTrial"] == true || data["is_preview"] == true {
            return Err(body.error(StatusCode::NOT_FOUND));
        }
        let path = reqwest::Url::parse(&url)
            .map(|u| u.path().to_ascii_lowercase())
            .unwrap_or_default();
        let format = string(&data["format"]).trim().to_ascii_lowercase();
        let encrypted_format = match format.as_str() {
            "mflac" | "mgg" => Some(format.as_str()),
            "" if path.ends_with(".mflac") => Some("mflac"),
            "" if path.ends_with(".mgg") => Some("mgg"),
            _ => None,
        };
        if let Some(format) = encrypted_format {
            let ekey = [
                data["ekey"].as_str(),
                data["sig"].as_str(),
                body["ekey"].as_str(),
                body["sig"].as_str(),
            ]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .ok_or_else(|| body.error(StatusCode::BAD_GATEWAY))?;
            url = self
                .media
                .register_kuwo(&url, ekey, format)
                .await
                .map_err(|error| body.private_error(error))?;
        }
        MusicUrl::new(url, actual).map_err(|error| body.private_error(error))
    }

    pub(super) async fn kw_info(&self, id: &str) -> Result<SongInfo> {
        let body = self
            .json(
                self.request(Method::GET, "https://musicpay.kuwo.cn/music.pay")?
                    .query(&[
                        ("ver", "MUSIC_9.1.1.2_BCS2"),
                        ("src", "mbox"),
                        ("op", "query"),
                        ("signver", "new"),
                        ("action", "play"),
                        ("ids", id),
                        ("accttype", "1"),
                        ("appuid", "38668888"),
                    ]),
            )
            .await?;
        let item = first(&body, "/songs/0")?;
        let pic = self
            .bytes(
                self.request(Method::GET, "https://artistpicserver.kuwo.cn/pic.web")?
                    .query(&[
                        ("corp", "kuwo"),
                        ("type", "rid_pic"),
                        ("pictype", "500"),
                        ("size", "500"),
                        ("rid", id),
                    ]),
            )
            .await
            .and_then(|response| {
                let status = response.status;
                let link = response.into_text()?;
                if link.starts_with("http") {
                    Ok(Some(link))
                } else {
                    crate::logging::UpstreamLog::http(status)
                        .with_response(link.as_bytes())
                        .warn("kw", "cover");
                    Ok(None)
                }
            })
            .inspect_err(|err: &ApiError| err.detail().warn("kw", "cover"))
            .ok()
            .flatten();
        Ok(SongInfo {
            song_id: item["id"].clone(),
            song_name: string(&item["name"]),
            artist_name: string(&item["artist"]),
            album_name: string(&item["album"]),
            album_id: item["albumid"].clone(),
            duration: item["duration"].as_f64().and_then(duration),
            cover_url: pic,
            kg: None,
            qq: None,
        })
    }

    pub(super) async fn kw_lyric(&self, id: &str) -> Result<Lyric> {
        let params =
            format!("user=12345,web,web,web&requester=localhost&req=1&rid=MUSIC_{id}&lrcx=1");
        let encrypted: Vec<u8> = params
            .bytes()
            .enumerate()
            .map(|(i, b)| b ^ b"yeelion"[i % 7])
            .collect();
        let target = format!(
            "https://newlyric.kuwo.cn/newlyric.lrc?{}",
            STANDARD.encode(encrypted)
        );
        let response = self.bytes(self.request(Method::GET, &target)?).await?;
        let data = response.bytes;
        let failure =
            |status| ApiError::platform_body(status, &data).with_http_status(response.status);
        if !data.starts_with(b"tp=content") {
            return Err(failure(StatusCode::NOT_FOUND));
        }
        let split = data
            .windows(4)
            .position(|b| b == b"\r\n\r\n")
            .ok_or_else(|| failure(StatusCode::BAD_GATEWAY))?;
        let plain = lyrics::inflate(&data[split + 4..]).map_err(|error| {
            let err = failure(StatusCode::BAD_GATEWAY);
            let mut detail = err.detail();
            detail.error = error.detail().error;
            err.with_log(detail)
        })?;
        let text = STANDARD
            .decode(
                plain
                    .iter()
                    .copied()
                    .filter(|b| !b.is_ascii_whitespace())
                    .collect::<Vec<_>>(),
            )
            .map_err(|err| failure(StatusCode::BAD_GATEWAY).caused_by(&err))?;
        let text: Vec<u8> = text
            .into_iter()
            .enumerate()
            .map(|(i, b)| b ^ b"yeelion"[i % 7])
            .collect();
        let (decoded, _, _) = encoding_rs::GB18030.decode(&text);
        Ok(lyrics::kuwo(&decoded))
    }
}
