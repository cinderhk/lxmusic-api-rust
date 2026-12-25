use crate::{
    config::Config,
    error::{ApiError, Result},
    logging::{JsonResponse, RequestFields, cache_response},
    model::{Quality, Source},
    providers::Providers,
};
use axum::{
    Router,
    extract::{Query, Request, State, rejection::QueryRejection},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use moka::future::Cache;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Semaphore, watch};
use tower_http::cors::CorsLayer;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub providers: Arc<Providers>,
    url_cache: Cache<String, JsonResponse>,
    metadata_cache: Cache<String, JsonResponse>,
    pub(crate) permits: Arc<Semaphore>,
    pub(crate) database: crate::database::Database,
    pub(crate) logins: Arc<crate::login::Logins>,
    pub(crate) reload_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) restarting: watch::Sender<bool>,
}
impl AppState {
    pub fn new(
        config: Config,
        database: crate::database::Database,
    ) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        config.validate()?;
        // 请求库同时启用了 ring 和 aws-lc-rs，QQ 扫码的 WebSocket 需要进程默认实现。
        // 另一个实例已完成安装时，沿用它选定的实现。
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        }
        let config = Arc::new(config);
        let providers = Arc::new(Providers::new(config.clone())?);
        Ok(Self {
            url_cache: Cache::builder()
                .max_capacity(config.cache.max_entries)
                .time_to_live(Duration::from_secs(
                    config
                        .cache
                        .url_ttl_secs
                        .min(600)
                        .min(config.media.ttl_secs),
                ))
                .build(),
            metadata_cache: Cache::builder()
                .max_capacity(config.cache.max_entries)
                .time_to_live(Duration::from_secs(config.cache.metadata_ttl_secs))
                .build(),
            permits: Arc::new(Semaphore::new(config.server.max_concurrent_requests)),
            database,
            logins: Arc::default(),
            reload_lock: Arc::default(),
            restarting: watch::Sender::new(false),
            config,
            providers,
        })
    }

    pub fn restart_requests(&self) -> watch::Receiver<bool> {
        self.restarting.subscribe()
    }
}

pub fn systemd_managed() -> bool {
    std::env::var("LX_SYSTEMD").as_deref() == Ok("1")
}

pub fn restart_executable() -> Option<PathBuf> {
    // Verify that systemd can still reopen the installed ExecStart path.
    let path = PathBuf::from(std::env::args_os().next()?);
    path.is_file().then_some(path)
}

pub fn router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/url", get(url))
        .route("/info", get(info))
        .route("/lyric", get(lyric))
        .route("/sources", get(sources))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));
    Router::new()
        .merge(protected)
        .route("/health", get(health))
        .route("/media/{id}", get(crate::media::serve))
        .layer(
            CorsLayer::permissive().expose_headers([axum::http::HeaderName::from_static(
                crate::request_context::REQUEST_ID_HEADER,
            )]),
        )
        .merge(crate::management::routes(&state))
        .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "接口不存在") })
        .layer(middleware::from_fn(crate::logging::request))
        .with_state(state)
}

async fn authenticate(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response> {
    if !axum::body::HttpBody::is_end_stream(request.body()) {
        tracing::debug!(body_present = true, "Signature rejected");
        return Err(crate::signature::denied());
    }
    let proof = crate::signature::verify(
        &request,
        &[],
        &state.providers.accounts.config().server.signing_keys,
    )
    .ok_or_else(crate::signature::denied)?;
    proof.consume(&state.database).await?;
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}
async fn health() -> Response {
    crate::logging::json(json!({
        "code": 200,
        "status": "ok",
        "service": env!("CARGO_PKG_NAME"),
        "version": env!("CARGO_PKG_VERSION"),
    }))
}
async fn sources(State(state): State<AppState>) -> Response {
    crate::logging::json(json!({"code":200,"data":capabilities(&state)}))
}
fn capabilities(state: &AppState) -> Value {
    let mut sources = serde_json::Map::new();
    for source in Source::ALL {
        if state.providers.enabled(source) {
            let qualities: &[&str] = if source == Source::Qishui {
                &["128k"]
            } else {
                &["128k", "320k", "flac", "flac24bit"]
            };
            sources.insert(
                source.as_str().into(),
                json!({
                    "name": source.as_str(),
                    "type": "music",
                    "actions": ["musicUrl"],
                    "qualitys": qualities,
                }),
            );
        }
    }
    Value::Object(sources)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MusicQuery {
    source: String,
    song_id: String,
    quality: Option<String>,
}

type QueryResult = std::result::Result<Query<MusicQuery>, QueryRejection>;

fn parse_query(q: QueryResult, state: &AppState) -> Result<(Source, String, Option<String>)> {
    let Query(q) = q.map_err(|err| {
        RequestFields::rejected("query", err.status());
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "需要 source 和 songId 查询参数",
        )
    })?;
    let source = Source::parse(&q.source)?;
    let id = source.validate_id(&q.song_id);
    RequestFields {
        platform: Some(source.as_str()),
        song_id: id.as_ref().ok().cloned(),
        quality: q
            .quality
            .as_deref()
            .and_then(|q| Quality::parse(q).ok())
            .map(Quality::as_str),
        ..Default::default()
    }
    .record();
    if !state.providers.enabled(source) {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "该平台已在配置中禁用",
        ));
    }
    Ok((source, id?, q.quality))
}

enum Action {
    Url(Quality),
    Info,
    Lyric,
}

impl Action {
    async fn execute(
        self,
        providers: &Providers,
        source: Source,
        id: &str,
    ) -> Result<JsonResponse> {
        let value = match self {
            Action::Url(quality) => {
                let url = providers.url(source, id, quality).await?;
                json!({"code":200,"message":"成功","url":url.url,"quality":url.quality})
            }
            Action::Info => {
                let info = providers.info(source, id).await?;
                json!({"code":200,"message":"成功","data":info})
            }
            Action::Lyric => {
                let lyric = providers.lyric(source, id).await?;
                json!({"code":200,"message":"成功","data":lyric})
            }
        };
        Ok(JsonResponse::new(value))
    }
}

async fn url(State(state): State<AppState>, q: QueryResult) -> Result<Response> {
    let (source, id, quality) = parse_query(q, &state)?;
    let quality = quality
        .as_deref()
        .ok_or_else(|| ApiError::bad("需要 quality 查询参数"))?;
    handle(&state, source, &id, Action::Url(Quality::parse(quality)?)).await
}

async fn info(State(state): State<AppState>, q: QueryResult) -> Result<Response> {
    let (source, id, _) = parse_query(q, &state)?;
    handle(&state, source, &id, Action::Info).await
}

async fn lyric(State(state): State<AppState>, q: QueryResult) -> Result<Response> {
    let (source, id, _) = parse_query(q, &state)?;
    handle(&state, source, &id, Action::Lyric).await
}

async fn handle(state: &AppState, source: Source, id: &str, operation: Action) -> Result<Response> {
    let (action, quality_name, cache) = match operation {
        Action::Url(quality) => ("url", quality.as_str(), &state.url_cache),
        Action::Info => ("info", "", &state.metadata_cache),
        Action::Lyric => ("lyric", "", &state.metadata_cache),
    };
    let generation = state.providers.accounts.generation(source);
    let key = format!(
        "{action}:{}:{id}:{quality_name}:{generation}",
        source.as_str()
    );
    // 托管服务按自身的链接有效期缓存，避免本地二次缓存已临近失效的链接。
    let delegated = matches!(operation, Action::Url(_))
        && state
            .config
            .accounts
            .lx
            .as_ref()
            .is_some_and(|lx| lx.sources.contains(&source));
    if delegated {
        let _permit = state.permits.try_acquire().map_err(|err| {
            ApiError::new(StatusCode::TOO_MANY_REQUESTS, "请求过多，请稍后重试").caused_by(&err)
        })?;
        let result = operation.execute(&state.providers, source, id).await;
        return Ok(cache_response(result, "bypass"));
    }
    if let Some(value) = cache.get(&key).await {
        return Ok(cache_response(value, "hit"));
    }
    let mut initialized = false;
    // 同一缓存键只执行一次上游请求和序列化，失败时不写入缓存。
    let result = cache
        .try_get_with(key, async {
            initialized = true;
            let _permit = state.permits.try_acquire().map_err(|err| {
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "请求过多，请稍后重试").caused_by(&err)
            })?;
            let timeout_secs = state.config.server.timeout_secs;
            let fetch = operation.execute(&state.providers, source, id);
            tokio::time::timeout(Duration::from_secs(timeout_secs), fetch)
                .await
                .map_err(|err| ApiError::timeout().caused_by(&err))?
        })
        .await;
    let result = result.map_err(|e: Arc<ApiError>| (*e).clone());
    Ok(cache_response(
        result,
        if initialized { "miss" } else { "shared" },
    ))
}
