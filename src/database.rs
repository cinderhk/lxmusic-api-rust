//! Single SQLite store for settings, saved accounts, devices and admin lockouts.
use crate::{
    config::Config,
    error::{ApiError, Result},
    logging::UpstreamLog,
    model::Source,
    providers::epoch,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::Value;
use std::{
    fs::OpenOptions,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

const FILE: &str = "data.db";
type StartupResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn storage_unavailable() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        "无法读写 data.db",
    )
}

pub(crate) fn storage_error(error: impl std::error::Error) -> ApiError {
    storage_unavailable().caused_by(&error)
}

pub(crate) fn sqlite_error(error: rusqlite::Error) -> ApiError {
    storage_unavailable().with_log(UpstreamLog {
        sqlite_code: error.sqlite_error().map(|e| e.extended_code),
        ..UpstreamLog::capture(&error)
    })
}

#[derive(Clone)]
pub struct Database(Arc<Mutex<Connection>>);

impl Database {
    pub fn open() -> StartupResult<Self> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(FILE) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let mut db = Connection::open_with_flags(
            FILE,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(3))?;
        let tx = db.transaction()?;
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS settings(
                key TEXT PRIMARY KEY, value TEXT NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS logins(
                source TEXT PRIMARY KEY, credential BLOB NOT NULL, saved_at INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS devices(
                source TEXT PRIMARY KEY, identity BLOB NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS admin_attempts(
                ip TEXT PRIMARY KEY, failures INTEGER NOT NULL CHECK(failures BETWEEN 1 AND 3),
                expires_at INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS admin_attempts_expiry ON admin_attempts(expires_at);
            CREATE TABLE IF NOT EXISTS api_nonces(
                nonce BLOB PRIMARY KEY, expires_at INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS api_nonce_expiry ON api_nonces(expires_at);
        ",
        )?;
        // Insert only missing settings, including the built-in Kuwo defaults.
        let defaults = serde_json::to_value(Config::default())?;
        {
            let mut seed = tx.prepare("INSERT OR IGNORE INTO settings(key,value) VALUES(?1,?2)")?;
            for (section, group) in defaults.as_object().unwrap() {
                for (field, value) in group.as_object().unwrap() {
                    let text = match value {
                        Value::String(s) => s.clone(),
                        _ => value.to_string(),
                    };
                    seed.execute(params![format!("{section}.{field}"), text])?;
                }
            }
        }
        tx.execute("DELETE FROM admin_attempts WHERE expires_at<=?1", [epoch()])?;
        tx.commit()?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    pub fn config(&self) -> StartupResult<Config> {
        let db = self.0.lock().map_err(|err| err.to_string())?;
        Self::read_config(&db)
    }

    pub(crate) fn read_config(db: &Connection) -> StartupResult<Config> {
        let mut values = serde_json::to_value(Config::default())?;
        let mut stmt = db.prepare("SELECT key,value FROM settings")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let raw: String = row.get(1)?;
            let Some((section, field)) = key.split_once('.') else {
                continue;
            };
            let Some(slot) = values.get_mut(section).and_then(|s| s.get_mut(field)) else {
                continue;
            };
            *slot = if slot.is_string() {
                Value::String(raw)
            } else {
                serde_json::from_str(&raw)?
            };
        }
        let mut config: Config = serde_json::from_value(values)
            .map_err(|_| "Invalid field type or address in data.db settings")?;
        if let Ok(key) = std::env::var("LX_ADMIN_KEY") {
            config.accounts.admin_key = key;
        }
        config.validate()?;
        Ok(config)
    }

    pub fn save_initial_admin_key(&self, key: &str) -> StartupResult<()> {
        let changed = self.connection()?.execute(
            "UPDATE settings SET value=?1 WHERE key='accounts.admin_key' AND value=''",
            [key],
        )?;
        if changed != 1 {
            return Err("Admin settings changed during startup. Restart the service".into());
        }
        Ok(())
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>> {
        self.0.lock().map_err(storage_error)
    }

    // Do not hold a SQLite connection on the async executor or during network I/O.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(crate::request_context::RequestContext::wrap(move || {
            let mut conn = db.connection()?;
            op(&mut conn).map_err(sqlite_error)
        }))
        .await
        .map_err(storage_error)?
    }

    pub(crate) fn login(&self, source: Source) -> Result<Option<(Vec<u8>, u64)>> {
        self.connection()?
            .query_row(
                "SELECT credential,saved_at FROM logins WHERE source=?1",
                [source.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(sqlite_error)
    }

    pub(crate) fn save_login(&self, source: Source, credential: Option<&[u8]>) -> Result<()> {
        let db = self.connection()?;
        if let Some(bytes) = credential {
            db.execute("INSERT INTO logins(source,credential,saved_at) VALUES(?1,?2,?3)
                ON CONFLICT(source) DO UPDATE SET credential=excluded.credential,saved_at=excluded.saved_at",
                params![source.as_str(),bytes,epoch()]).map_err(sqlite_error)?;
        } else {
            db.execute("DELETE FROM logins WHERE source=?1", [source.as_str()])
                .map_err(sqlite_error)?;
        }
        Ok(())
    }

    pub(crate) async fn device<T>(
        &self,
        source: Source,
        create: impl FnOnce() -> Result<T>,
    ) -> Result<T>
    where
        T: serde::Serialize + serde::de::DeserializeOwned,
    {
        let name = source.as_str();
        let saved: Option<Vec<u8>> = self
            .run(move |db| {
                db.query_row(
                    "SELECT identity FROM devices WHERE source=?1",
                    [name],
                    |row| row.get(0),
                )
                .optional()
            })
            .await?;
        if let Some(bytes) = saved {
            return serde_json::from_slice(&bytes).map_err(storage_error);
        }
        let bytes = serde_json::to_vec(&create()?).map_err(storage_error)?;
        let stored: Vec<u8> = self
            .run(move |db| {
                db.execute(
                    "INSERT OR IGNORE INTO devices(source,identity) VALUES(?1,?2)",
                    params![name, bytes],
                )?;
                db.query_row(
                    "SELECT identity FROM devices WHERE source=?1",
                    [name],
                    |row| row.get(0),
                )
            })
            .await?;
        serde_json::from_slice(&stored).map_err(storage_error)
    }
}
