mod kg;
mod kw;
mod managed;
mod mg;
mod qishui;
mod tx;
mod wy;

use crate::{
    accounts::{Accounts, Mode, Selection},
    config::Config,
    error::{ApiError, Result},
    logging::{
        UpstreamLog,
        upstream::{self, HttpBody, Kind},
    },
    model::{Lyric, MusicUrl, Quality, SongInfo, Source},
};
use reqwest::{Client, Method, RequestBuilder, Url};
use serde_json::Value;
use std::{
    ops::Deref,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(crate) struct UpstreamJson {
    value: Value,
    raw: String,
    pub(crate) status: reqwest::StatusCode,
}
impl UpstreamJson {
    pub(crate) fn parse(response: HttpBody) -> Result<Self> {
        let status = response.status;
        let raw = response.into_text()?;
        let value = serde_json::from_str(&raw).map_err(|err| {
            ApiError::platform(reqwest::StatusCode::BAD_GATEWAY, &raw)
                .with_http_status(status)
                .caused_by(&err)
        })?;
        Ok(Self { value, raw, status })
    }

    pub(crate) fn detail(&self) -> UpstreamLog {
        UpstreamLog::http(self.status).with_response(self.raw.as_bytes())
    }

    pub(crate) fn attach(&self, err: ApiError) -> ApiError {
        let mut detail = err.detail().with_response(self.raw.as_bytes());
        detail.status = Some(self.status);
        err.with_log(detail)
    }

    fn error(&self, status: reqwest::StatusCode) -> ApiError {
        ApiError::platform(status, &self.raw).with_http_status(self.status)
    }

    fn private_error(&self, err: ApiError) -> ApiError {
        err.with_upstream(&self.raw).with_http_status(self.status)
    }

    // 只保留需要的子对象，错误响应仍使用平台原文。
    fn into_item(mut self, paths: &[&str]) -> Result<Self> {
        for path in paths {
            if let Some(item) = self.value.pointer_mut(path).filter(|item| !item.is_null()) {
                self.value = item.take();
                return Ok(self);
            }
        }
        Err(self.error(reqwest::StatusCode::NOT_FOUND))
    }
}
impl Deref for UpstreamJson {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.value
    }
}
#[derive(Clone)]
pub struct Providers {
    pub(crate) accounts: Arc<Accounts>,
    selected: Option<Source>,
    pub(crate) control: Client,
    pub(crate) config: Arc<Config>,
    client: Client,
    next_kw_source: Arc<AtomicUsize>,
    pub(crate) media: Arc<crate::media::MediaService>,
}

impl Providers {
    pub fn new(config: Arc<Config>) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let client = Client::builder()
            .user_agent(crate::USER_AGENT)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(config.server.timeout_secs))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()?;
        let media = crate::media::MediaService::new(config.clone())?;
        Ok(Self {
            accounts: Arc::new(Accounts::new(config.clone())),
            selected: None,
            control: Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            config,
            client,
            media: Arc::new(media),
            next_kw_source: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub fn enabled(&self, source: Source) -> bool {
        self.accounts.config().enabled(source)
    }

    pub(crate) fn request(&self, method: Method, target: &str) -> Result<RequestBuilder> {
        let url = Url::parse(target)
            .map_err(|err| ApiError::upstream("平台地址格式错误").caused_by(&err))?;
        Ok(self.client.request(method, url))
    }

    pub(crate) async fn bytes(&self, request: RequestBuilder) -> Result<HttpBody> {
        let kind = if self.selected.is_some() {
            Kind::Private
        } else {
            Kind::Public
        };
        upstream::fetch_response(request, self.config.server.max_response_bytes, kind).await
    }

    pub(crate) async fn json(&self, request: RequestBuilder) -> Result<UpstreamJson> {
        UpstreamJson::parse(self.bytes(request).await?)
    }

    pub(crate) async fn text(&self, request: RequestBuilder) -> Result<String> {
        self.bytes(request).await?.into_text()
    }

    fn pick<'a, T>(&self, source: Source, candidates: &'a [T]) -> Option<&'a T> {
        if candidates.len() < 2 {
            return candidates.first();
        }
        let index = self.next_kw_source.fetch_add(1, Ordering::Relaxed) % candidates.len();
        tracing::debug!(
            platform = source.as_str(),
            count = candidates.len(),
            index,
            "Source selected"
        );
        Some(&candidates[index])
    }

    fn with_selection(&self, selection: &Selection) -> Self {
        Self {
            config: selection.config.clone(),
            selected: matches!(selection.mode, Mode::Direct | Mode::Web)
                .then_some(selection.source),
            ..self.clone()
        }
    }

    pub async fn url(&self, source: Source, id: &str, quality: Quality) -> Result<MusicUrl> {
        let selection = self.accounts.for_request(source)?;
        self.fetch_url(&selection, id, quality).await
    }

    async fn fetch_url(&self, s: &Selection, id: &str, quality: Quality) -> Result<MusicUrl> {
        let scoped = self.with_selection(s);
        let fetch = async {
            tracing::debug!(
                platform = s.source.as_str(),
                mode = serde_json::json!(s.mode).as_str(),
                song_id = id,
                quality = quality.as_str(),
                "Resolving playback URL"
            );
            if !s.config.enabled(s.source) {
                return Err(ApiError::new(
                    reqwest::StatusCode::SERVICE_UNAVAILABLE,
                    "平台已关闭",
                ));
            }
            if s.mode == Mode::Lx {
                scoped.lx_url(s.source, id, quality).await
            } else {
                scoped.direct_url(s.source, id, quality).await
            }
        };
        let result = tokio::time::timeout(Duration::from_secs(s.config.server.timeout_secs), fetch)
            .await
            .unwrap_or_else(|err| Err(ApiError::timeout().caused_by(&err)));
        // 能播放公开曲目不能证明登录有效，也不能推迟登录检查。
        if let Some(issue) = result.as_ref().err().and_then(|e| e.account_issue) {
            self.accounts.report_issue(s, issue);
        }
        self.public_result(s, result)
    }

    async fn direct_url(&self, source: Source, id: &str, quality: Quality) -> Result<MusicUrl> {
        match source {
            Source::Kw => self.kw_url(id, quality).await,
            Source::Kg => self.kg_url(id, quality).await,
            Source::Tx => self.tx_url(id, quality).await,
            Source::Wy => self.wy_url(id, quality).await,
            Source::Mg => self.mg_url(id, quality).await,
            Source::Qishui => self.qishui_url(id, quality).await,
        }
    }
    // 登录请求的失败响应有时包含账号资料或签名字段，不能原样返回。
    fn public_result<T>(&self, selected: &Selection, result: Result<T>) -> Result<T> {
        result.map_err(|e| {
            if !matches!(selected.mode, Mode::Direct | Mode::Web)
                || e.account_issue.is_some()
                || e.status == reqwest::StatusCode::BAD_REQUEST
            {
                return e;
            }
            let message = match e.status {
                reqwest::StatusCode::NOT_FOUND => "平台无法提供该曲目、音质或资源",
                reqwest::StatusCode::GATEWAY_TIMEOUT => "平台响应超时",
                _ => "平台请求失败，请检查账号状态和上游服务",
            };
            let public = ApiError::new(e.status, message);
            e.for_client(public)
        })
    }

    async fn metadata<T>(
        &self,
        source: Source,
        fetch: impl AsyncFnOnce(&Self) -> Result<T>,
    ) -> Result<T> {
        if source == Source::Kw {
            return fetch(self).await;
        }
        // QQ、酷狗的歌曲资料与歌词接口不使用播放凭据。
        if matches!(source, Source::Tx | Source::Kg) {
            let view = Self {
                config: self.accounts.config(),
                ..self.clone()
            };
            return fetch(&view).await;
        }
        let selected = self.accounts.for_request(source)?;
        let result = fetch(&self.with_selection(&selected)).await;
        if let Some(issue) = result.as_ref().err().and_then(|e| e.account_issue) {
            self.accounts.report_issue(&selected, issue);
        }
        self.public_result(&selected, result)
    }

    pub async fn info(&self, source: Source, id: &str) -> Result<SongInfo> {
        self.metadata(source, async |view| view.direct_info(source, id).await)
            .await
    }
    async fn direct_info(&self, source: Source, id: &str) -> Result<SongInfo> {
        match source {
            Source::Kw => self.kw_info(id).await,
            Source::Kg => self.kg_info(id).await,
            Source::Tx => self.tx_info(id).await,
            Source::Wy => self.wy_info(id).await,
            Source::Mg => self.mg_info(id).await,
            Source::Qishui => self.qishui_info(id).await,
        }
    }
    pub async fn lyric(&self, source: Source, id: &str) -> Result<Lyric> {
        self.metadata(source, async |view| view.direct_lyric(source, id).await)
            .await
    }
    async fn direct_lyric(&self, source: Source, id: &str) -> Result<Lyric> {
        match source {
            Source::Kw => self.kw_lyric(id).await,
            Source::Kg => self.kg_lyric(id).await,
            Source::Tx => self.tx_lyric(id).await,
            Source::Wy => self.wy_lyric(id).await,
            Source::Mg => self.mg_lyric(id).await,
            Source::Qishui => self.qishui_lyric(id).await,
        }
    }
}

pub(crate) fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn first<'a>(value: &'a UpstreamJson, path: &str) -> Result<&'a Value> {
    value
        .pointer(path)
        .filter(|v| !v.is_null())
        .ok_or_else(|| value.error(reqwest::StatusCode::NOT_FOUND))
}
pub(crate) fn check_quality(
    actual: Quality,
    requested: Quality,
    response: &UpstreamJson,
) -> Result<()> {
    tracing::debug!(
        actual = actual.as_str(),
        requested = requested.as_str(),
        "Upstream audio quality"
    );
    if actual == requested {
        Ok(())
    } else {
        Err(response.error(reqwest::StatusCode::NOT_FOUND))
    }
}
