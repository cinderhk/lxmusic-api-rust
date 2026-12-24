#[cfg(target_os = "linux")]
mod systemd;

#[cfg(target_os = "linux")]
use lxmusic_api_rust::{
    app::{AppState, router, systemd_managed},
    logging,
    model::Source,
};
use lxmusic_api_rust::{database::Database, logging::JsonLines};
use std::process::ExitCode;
#[cfg(target_os = "linux")]
use std::{future::IntoFuture, time::Duration};
#[cfg(target_os = "linux")]
use tracing::level_filters::LevelFilter;
#[cfg(target_os = "linux")]
use tracing_subscriber::prelude::*;

fn main() -> ExitCode {
    match run() {
        Ok(false) => ExitCode::SUCCESS,
        // The installed unit restarts on exit status 75 after a web restart request.
        Ok(true) => ExitCode::from(75),
        Err(error) => {
            eprintln!("{}", JsonLines::fatal(error.as_ref()));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let name = env!("CARGO_PKG_NAME");
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("-h" | "--help"), None) => {
            println!("{name} [--init | -v | --version | -h | --help]");
            println!("Run without arguments to enable and start the systemd service on Linux.");
            println!("  --init         Initialize data.db and exit.");
            println!("  -v, --version  Show the version and exit.");
            println!("  -h, --help     Show this help and exit.");
            Ok(false)
        }
        (Some("-v" | "--version"), None) => {
            println!("{name} {}", env!("CARGO_PKG_VERSION"));
            Ok(false)
        }
        (Some("--init"), None) => {
            Database::open()?;
            Ok(false)
        }
        #[cfg(target_os = "linux")]
        (None, None) if systemd::available() => {
            if systemd_managed() {
                systemd::verify_main_pid()?;
                serve()
            } else {
                systemd::start()?;
                Ok(false)
            }
        }
        (None, None) => Err("Running the API requires Linux with systemd.".into()),
        _ => Err(format!("Unknown argument. Run {name} --help").into()),
    }
}

#[cfg(target_os = "linux")]
#[tokio::main]
async fn serve() -> Result<bool, Box<dyn std::error::Error>> {
    let database = Database::open()?;
    let mut config = database.config()?;
    // An explicitly empty environment override still disables the admin routes.
    let first_login =
        config.accounts.admin_key.is_empty() && std::env::var_os("LX_ADMIN_KEY").is_none();
    if first_login {
        let mut bytes = [0u8; 32];
        getrandom::getrandom(&mut bytes).map_err(|_| "Failed to generate admin key")?;
        config.accounts.admin_key = hex::encode(bytes);
    }
    let level = config.server.log_level.parse::<LevelFilter>()?;
    let (writer, _log_guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .buffered_lines_limit(config.server.log_queue_capacity)
        .lossy(false)
        .finish(std::io::stdout());
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .event_format(JsonLines)
                .with_writer(writer)
                .with_ansi(false)
                .with_filter(
                    tracing_subscriber::filter::Targets::new()
                        .with_target(env!("CARGO_CRATE_NAME"), level),
                ),
        )
        .init();
    tracing::info!(database = "data.db", log_level = %config.server.log_level,
        log_queue_capacity = config.server.log_queue_capacity, timeout_secs = config.server.timeout_secs, "Configuration loaded");
    let state = AppState::new(config, database.clone())
        .map_err(|error| format!("Service initialization failed: {error}"))?;
    let enabled: Vec<_> = Source::ALL
        .into_iter()
        .filter(|source| state.providers.enabled(*source))
        .map(Source::as_str)
        .collect();
    tracing::debug!(sources = %serde_json::json!(enabled), public_url = %logging::url(&state.config.server.public_url),
        signing_keys = state.config.server.signing_keys.len(), max_concurrent_requests = state.config.server.max_concurrent_requests,
        cache_entries = state.config.cache.max_entries, media_max_file_bytes = state.config.media.max_file_bytes,
        "Service settings");
    let listen = state.config.server.listen;
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|error| format!("Failed to bind listener {listen}: {error}"))?;
    let state = state
        .start_account_tasks()
        .map_err(|err| logging::error_reason(&err).into_owned())?;
    let address = listener.local_addr()?;
    if first_login {
        // Only publish a key after binding, restoring accounts and winning the database write.
        let key = &state.config.accounts.admin_key;
        database.save_initial_admin_key(key)?;
        eprintln!("{}", JsonLines::initial_admin_key(key));
    }
    tracing::info!(listen=%address,"Music API started");
    let mut restart = state.restart_requests();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = stopped.await;
    })
    .into_future();
    tokio::pin!(server);
    let shutdown = shutdown();
    tokio::pin!(shutdown);
    let restarting = tokio::select! {
        biased;
        result = &mut server => { result?; return Ok(false); },
        _ = &mut shutdown => false,
        Ok(()) = restart.changed() => true,
    };
    drop(restart);
    // Stop accepting new connections and let the admin response reach the caller.
    let _ = stop.send(());
    if restarting {
        tokio::select! {
            biased;
            _ = &mut shutdown => return Ok(false),
            result = server => result?,
            _ = tokio::time::sleep(Duration::from_secs(15)) => {
                tracing::warn!("Restart drain deadline exceeded");
            }
        }
    } else {
        server.await?;
    }
    tracing::info!(restarting, "Music API stopped");
    Ok(restarting)
}

#[cfg(target_os = "linux")]
async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("SIGTERM handler");
    tokio::select! {_=tokio::signal::ctrl_c()=>{},_=terminate.recv()=>{}}
    tracing::info!("Shutdown signal received");
}
