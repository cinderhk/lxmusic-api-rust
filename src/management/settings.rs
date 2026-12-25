use crate::{
    app::AppState,
    config::{Config, Kuwo},
    database::{Database, sqlite_error},
    error::{ApiError, Result},
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    hash::{BuildHasher, Hash, RandomState},
    sync::LazyLock,
};

// Never serialize the raw config into an API response. This list is also the write allowlist.
const EDITABLE: &[&str] = &[
    "server.listen",
    "server.public_url",
    "server.log_level",
    "server.timeout_secs",
    "server.log_queue_capacity",
    "server.max_concurrent_requests",
    "server.max_response_bytes",
    "accounts.check_secs",
    "accounts.reload_secs",
    "accounts.warning_secs",
    "accounts.web_refresh_secs",
    "accounts.trusted_proxies",
    "cache.max_entries",
    "cache.url_ttl_secs",
    "cache.metadata_ttl_secs",
    "media.max_file_bytes",
    "media.cache_bytes",
    "media.ttl_secs",
    "media.max_downloads",
];

type Values = BTreeMap<String, Value>;

fn values(config: &Config) -> Values {
    let data = json!(config);
    EDITABLE
        .iter()
        .map(|key| {
            let (section, field) = key.split_once('.').unwrap();
            (key.to_string(), data[section][field].clone())
        })
        .collect()
}

// Opaque per-process version for concurrent admin tabs, including write-only keys.
fn revision(data: impl Hash) -> String {
    static HASH: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    format!("{:016x}", HASH.hash_one(data))
}

fn view(saved: &Config, running: &Config) -> Value {
    static INSTANCE_ID: LazyLock<String> =
        LazyLock::new(|| uuid::Uuid::now_v7().simple().to_string());
    let fields = values(saved);
    let live = values(running);
    let pending: Vec<_> = fields
        .iter()
        .filter(|(key, v)| live.get(*key) != Some(*v))
        .map(|(key, _)| key)
        .collect();
    let keys = &saved.server.signing_keys;
    let hints: Vec<_> = keys.iter().map(|k| &k[k.len() - 6..]).collect();
    json!({
        "instance_id": INSTANCE_ID.as_str(),
        "revision": revision((&fields, keys)),
        "values": fields,
        "pending": pending,
        "key_hints": hints,
        "active_listen": running.server.listen,
        "keys_pending": keys != &running.server.signing_keys
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Restart {
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    revision: String,
    #[serde(default)]
    changes: Values,
    #[serde(default)]
    remove: Vec<usize>,
    #[serde(default)]
    add: Vec<String>,
}

fn invalid_json(err: JsonRejection) -> ApiError {
    crate::logging::RequestFields::rejected("json", err.status());
    invalid()
}

fn invalid() -> ApiError {
    ApiError::bad("设置值无效，请检查输入")
}

fn read(db: &Connection) -> Result<Config> {
    Database::read_config(db).map_err(|err| invalid().caused_by(err.as_ref()))
}

fn check_revision(expected: &str, data: impl Hash) -> Result<()> {
    if expected != revision(data) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "配置已被其他页面修改，请重新加载",
        ));
    }
    Ok(())
}

fn check_running(state: &AppState) -> Result<()> {
    if *state.restarting.borrow() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "服务正在重启，请稍后重试",
        ));
    }
    Ok(())
}

pub(super) async fn restart(
    State(state): State<AppState>,
    body: std::result::Result<Json<Restart>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>)> {
    let Json(request) = body.map_err(invalid_json)?;
    let _guard = state.reload_lock.lock().await;
    check_running(&state)?;
    let saved = state.database.run(|db| Ok(read(db))).await??;
    check_revision(
        &request.revision,
        (&values(&saved), &saved.server.signing_keys),
    )?;

    let current = state.config.server.listen;
    let target = saved.server.listen;
    if current != target {
        let mut probe = target;
        // The old wildcard listener may own the target port until shutdown.
        if current.port() == target.port()
            && (current.ip().is_unspecified() || target.ip().is_unspecified())
        {
            probe.set_port(0);
        }
        tokio::net::TcpListener::bind(probe).await.map_err(|err| {
            tracing::debug!(listen = %target, os_code = err.raw_os_error(), "Restart listener check failed");
            ApiError::new(StatusCode::CONFLICT, "无法监听新地址，请检查 IP 或端口占用").caused_by(&err)
        })?;
    }
    if crate::app::restart_executable().is_none() || state.restarting.send(true).is_err() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "当前实例无法自行重启",
        ));
    }
    tracing::info!(current = %current, target = %target, systemd = crate::app::systemd_managed(), "Restart requested");
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"status": "restarting", "listen": target})),
    ))
}

pub(super) async fn get(State(state): State<AppState>) -> Result<Json<Value>> {
    let accounts = state.providers.accounts.clone();
    state
        .database
        .run(move |db| Ok(read(db).map(|cfg| Json(view(&cfg, &accounts.config())))))
        .await?
}

pub(super) async fn update(
    State(state): State<AppState>,
    body: std::result::Result<Json<Update>, JsonRejection>,
) -> Result<Json<Value>> {
    let Json(update) = body.map_err(invalid_json)?;
    let accounts = state.providers.accounts.clone();
    let lock = state.reload_lock.clone().lock_owned().await;
    check_running(&state)?;
    state
        .database
        .run(move |db| {
            let _guard = lock;
            let changes = tracing::enabled!(tracing::Level::INFO)
                .then(|| json!(update.changes.keys().collect::<Vec<_>>()).to_string());
            let result = save(db, update, &accounts.config()).map(|cfg| {
                accounts.set_signing_keys(cfg.server.signing_keys.clone());
                let response = view(&cfg, &accounts.config());
                tracing::info!(
                    changes = changes.as_deref(),
                    pending = %response["pending"],
                    signing_keys = cfg.server.signing_keys.len(),
                    "Settings saved"
                );
                Json(response)
            });
            Ok(result)
        })
        .await?
}

fn save(db: &mut Connection, mut update: Update, running: &Config) -> Result<Config> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sqlite_error)?;
    let before = read(&tx)?;
    let current = values(&before);
    let mut keys = before.server.signing_keys;
    check_revision(&update.revision, (&current, &keys))?;
    for (key, value) in &update.changes {
        let original = current.get(key).ok_or_else(invalid)?;
        if !(original.is_string() && value.is_string()
            || original.is_u64() && value.is_u64()
            || original.is_array() && value.is_array())
        {
            return Err(invalid());
        }
        if key == "server.listen"
            && value
                .as_str()
                .and_then(|s| s.parse::<std::net::SocketAddr>().ok())
                .is_none_or(|a| a.port() == 0)
        {
            return Err(ApiError::bad("监听地址须包含 IP 和有效端口"));
        }
    }
    if !update.remove.is_empty() || !update.add.is_empty() {
        update.remove.sort_unstable();
        update.remove.dedup();
        for index in update.remove.into_iter().rev() {
            if index >= keys.len() {
                return Err(invalid());
            }
            keys.remove(index);
        }
        keys.extend(update.add);

        update
            .changes
            .insert("server.signing_keys".into(), json!(keys));
    }
    for (key, value) in update.changes {
        write_setting(&tx, &key, value)?;
    }
    // Validate the entire resulting configuration with the same rules as startup.
    let after = read(&tx)?;
    if after
        .server
        .signing_keys
        .contains(&running.accounts.admin_key)
    {
        return Err(ApiError::bad("签名密钥不能与管理密钥相同"));
    }
    tx.commit().map_err(sqlite_error)?;
    Ok(after)
}

fn write_setting(db: &Connection, key: &str, value: Value) -> Result<()> {
    let text = match value {
        Value::String(s) => s,
        _ => value.to_string(),
    };
    db.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, text],
    )
    .map_err(sqlite_error)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KuwoUpdate {
    revision: String,
    config: Kuwo,
}

// Only the authenticated editor needs the actual values. Keep them out of the
// periodically polled account summary and the general settings response.
pub(super) async fn get_kuwo(State(state): State<AppState>) -> Result<Json<Value>> {
    let saved = state.database.run(|db| Ok(read(db))).await??;
    Ok(Json(json!({
        "revision": revision(&saved.kw),
        "config": saved.kw,
    })))
}

pub(super) async fn update_kuwo(
    State(state): State<AppState>,
    body: std::result::Result<Json<KuwoUpdate>, JsonRejection>,
) -> Result<Json<Value>> {
    let Json(update) = body.map_err(invalid_json)?;
    let accounts = state.providers.accounts.clone();
    let lock = state.reload_lock.clone().lock_owned().await;
    check_running(&state)?;
    state
        .database
        .run(move |db| {
            let _guard = lock;
            Ok(save_kuwo(db, update).map(|kw| {
                tracing::info!(
                    platform = "kw",
                    enabled = kw.enabled,
                    mode = %kw.request_mode,
                    source_count = kw.source_list.len(),
                    "Platform settings saved"
                );
                accounts.set_kuwo(kw);
            }))
        })
        .await??;
    Ok(state.admin_summary())
}

fn save_kuwo(db: &mut Connection, update: KuwoUpdate) -> Result<Kuwo> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sqlite_error)?;
    check_revision(&update.revision, &read(&tx)?.kw)?;
    let kw = update.config;
    write_setting(&tx, "kw.enabled", Value::Bool(kw.enabled))?;
    write_setting(&tx, "kw.request_mode", Value::String(kw.request_mode))?;
    write_setting(&tx, "kw.user", Value::String(kw.user))?;
    write_setting(&tx, "kw.source_list", json!(kw.source_list))?;
    let saved = read(&tx)?.kw;
    tx.commit().map_err(sqlite_error)?;
    Ok(saved)
}
