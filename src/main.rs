use ha_utility_bill::{App, api::{Role, router}, ocr::Ocr, storage::Storage};
use sqlx::postgres::PgPoolOptions;
use std::{env, error::Error, fs, io::ErrorKind, os::unix::fs::PermissionsExt, path::Path, sync::Arc};
use tokio::{net::UnixListener, signal::unix::{SignalKind, signal}, sync::{Semaphore, watch}};

fn var(name: &str) -> Result<String, String> {
    env::var(name).ok().filter(|v| !v.is_empty()).ok_or(format!("{name} is not set"))
}

fn listen(path: &str) -> std::io::Result<UnixListener> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .init();
    let storage = Storage::new(&var("WEBDAV_URL")?, var("WEBDAV_USERNAME")?, var("WEBDAV_TOKEN")?)?;
    let pool = PgPoolOptions::new().max_connections(5).connect(&var("DATABASE_URL")?).await?;
    sqlx::migrate!().run(&pool).await?;
    let model = env::var("OCR_MODEL").unwrap_or_else(|_| "models/rec.onnx".into());
    let ocr = Ocr::load(Path::new(&model))
        .inspect_err(|e| tracing::warn!("no ocr, readings must be typed: {e}"))
        .ok();
    let app = App { pool, storage, ocr, ocr_turn: Arc::new(Semaphore::new(1)), reset: Arc::new(tokio::sync::Mutex::new(Default::default())), now: Arc::new(chrono::Utc::now) };

    let (stop, stopped) = watch::channel(());
    let mut servers = tokio::task::JoinSet::new();
    for (name, role) in [("LANDLORD_SOCKET", Role::Landlord), ("TENANT_SOCKET", Role::Tenant)] {
        let listener = listen(&var(name)?)?;
        let mut stopped = stopped.clone();
        let router = router(app.clone(), role);
        servers.spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = stopped.changed().await;
                })
                .await
        });
    }
    tracing::info!("ready");
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
        // one socket without the other is useless, let the container restart
        Some(result) = servers.join_next() => { result??; return Err("server stopped".into()); }
    }
    stop.send(())?;
    while let Some(result) = servers.join_next().await {
        result??;
    }
    Ok(())
}
