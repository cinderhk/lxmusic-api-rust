use super::{Providers, UpstreamJson};
use crate::{
    error::{ApiError, Result},
    model::{Lyric, MusicUrl, Quality, SongInfo, singers, string},
};
use reqwest::{Method, RequestBuilder, StatusCode};

impl Providers {
    async fn mg_json(&self, request: RequestBuilder) -> Result<UpstreamJson> {
        // 资料请求没有携带 SIM 登录凭据，取链接口也可能单独拒绝网页账号。
        // 只用咪咕音乐的登录检查接口判定 SIM 登录是否有效。
        if self.config.mg.web_session.is_some() {
            self.json(request).await
        } else {
            self.account_json(request).await
        }
    }

    fn mg_headers(&self, request: RequestBuilder) -> RequestBuilder {
        let mut r = request
            .header("User-Agent", "okhttp/3.12.12")
            .header("channel", "0146951")
            .header("deviceId", &self.config.mg.device_id)
            .header("Referer", "https://music.migu.cn/");
        if !self.config.mg.token.is_empty() {
            r = r.header("token", &self.config.mg.token);
        }
        if !self.config.mg.uid.is_empty() {
            r = r.header("uid", &self.config.mg.uid);
        }
        r
    }
    async fn mg_resource(&self, id: &str) -> Result<UpstreamJson> {
        let b = self
            .mg_json(
                self.mg_headers(
                    self.request(
                        Method::POST,
                        "https://c.musicapp.migu.cn/MIGUM2.0/v1.0/content/resourceinfo.do",
                    )?
                    .query(&[("resourceType", "2")])
                    .form(&[("resourceId", id)]),
                ),
            )
            .await?;
        b.into_item(&["/resource/0", "/data/resource/0"])
    }
    pub(super) async fn mg_url(&self, id: &str, quality: Quality) -> Result<MusicUrl> {
        let flag = match quality {
            Quality::K128 => "PQ",
            Quality::K320 => "HQ",
            Quality::Flac => "SQ",
            Quality::Hires => "ZQ",
        };
        const LISTEN: &str = "https://app.c.nf.migu.cn/MIGUM2.0/v2.0/content/listen-url";
        // Web credentials stay on the music service. Never forward them on redirects
        // or attach them to public metadata, lyric or media downloads.
        let request = match &self.config.mg.web_session {
            Some(session) => self
                .control
                .get(LISTEN)
                .header("Referer", "https://music.migu.cn/")
                .header("pacmtoken", session.clone()),
            None => self.mg_headers(self.request(Method::GET, LISTEN)?),
        };
        let b = self
            .mg_json(request.query(&[
                ("netType", "00"),
                ("resourceType", "2"),
                ("songId", id),
                ("toneFlag", flag),
            ]))
            .await?;
        if b["code"] != "000000" && b["returnCode"] != "000000" {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let d = b.get("data").unwrap_or(&b);
        let actual = d["toneFlag"].as_str().unwrap_or(flag);
        if actual != flag {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        if d["isTrial"].as_bool() == Some(true) || d["isPreview"].as_bool() == Some(true) {
            return Err(ApiError::platform(StatusCode::NOT_FOUND, &b));
        }
        let url = d["url"]
            .as_str()
            .or_else(|| d["playUrl"].as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &b))?;
        MusicUrl::new(url, quality).map_err(|error| error.with_upstream(&b))
    }
    pub(super) async fn mg_info(&self, id: &str) -> Result<SongInfo> {
        let i = self.mg_resource(id).await?;
        Ok(SongInfo {
            song_id: i["songId"].clone(),
            song_name: string(&i["songName"]),
            artist_name: singers(&i["artists"]),
            album_name: string(&i["album"]),
            album_id: i["albumId"].clone(),
            duration: i["length"].as_str().map(str::to_owned),
            cover_url: i["albumImgs"][0]["img"].as_str().map(str::to_owned),
            kg: None,
            qq: None,
        })
    }
    pub(super) async fn mg_lyric(&self, id: &str) -> Result<Lyric> {
        let info = self.mg_resource(id).await?;
        let url = info["lrcUrl"]
            .as_str()
            .ok_or_else(|| ApiError::platform(StatusCode::NOT_FOUND, &info))?;
        // 只读取平台下发的咪咕歌词 URL，客户端不能指定任意目标。
        let u = reqwest::Url::parse(url)
            .map_err(|_| ApiError::platform(StatusCode::BAD_GATEWAY, &info))?;
        if !u
            .host_str()
            .is_some_and(|h| h.ends_with(".migu.cn") || h == "migu.cn")
        {
            return Err(ApiError::platform(StatusCode::BAD_GATEWAY, &info));
        }
        Ok(Lyric {
            lyric: self.text(self.request(Method::GET, url)?).await?,
            ..Default::default()
        })
    }
}
