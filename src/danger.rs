//! System reset: archive everything to WebDAV, then wipe storage and the database to an empty state.
//! Irreversible. The archive is the only way back, so it is written and verified before anything is deleted.

use crate::{App, Progress, db, error::{Result, conflict, internal, invalid}, storage};
use std::io::Write;

/// The tables emptied by a reset. `_sqlx_migrations` is left alone so the schema stays migrated.
const TRUNCATE: &str = "truncate settings, tenancy, period, room, meter, file, reading, energy_state, \
    energy_hold, energy_day, correction, cost_item, down_payment, bill, rate, energy_reading, energy_price \
    restart identity cascade";

/// Validates the confirmation, then runs the reset in the background. Returns once it has started.
pub async fn start(app: &App, confirm: &str) -> Result<()> {
    let tenancy = db::tenancy(&mut *app.pool.acquire().await?).await?;
    let name = tenancy.map(|t| t.name).unwrap_or_default();
    if name.is_empty() || confirm.trim() != name {
        return Err(invalid("Bitte den genauen Namen der Mieter zur Bestätigung eingeben."));
    }
    {
        let mut p = app.reset.lock().await;
        if p.running {
            return Err(conflict("Das Zurücksetzen läuft bereits."));
        }
        *p = Progress { running: true, phase: "Vorbereiten".into(), ..Default::default() };
    }
    let app = app.clone();
    tokio::spawn(async move {
        let result = run(&app).await;
        let mut p = app.reset.lock().await;
        p.running = false;
        match result {
            Ok(()) => {
                p.phase = "Fertig".into();
                p.done_at_least_once = true;
            }
            Err(e) => p.error = Some(e.1),
        }
    });
    Ok(())
}

async fn set(app: &App, phase: &str, done: u32, total: u32) {
    let mut p = app.reset.lock().await;
    p.phase = phase.to_string();
    p.done = done;
    p.total = total;
}

async fn run(app: &App) -> Result<()> {
    let files: Vec<(String, String)> = sqlx::query_as("select path, sha256 from file")
        .fetch_all(&app.pool).await?;

    // 1. collect every stored file
    set(app, "Dateien lesen", 0, files.len() as u32).await;
    let mut contents = vec![];
    for (i, (path, hash)) in files.iter().enumerate() {
        let data = app.storage.get(path, hash).await.map_err(internal)?;
        contents.push((path.clone(), data));
        set(app, "Dateien lesen", (i + 1) as u32, files.len() as u32).await;
    }

    // 2. zip them (blocking, off the async runtime)
    set(app, "Archiv packen", 0, 1).await;
    let archive = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (path, data) in &contents {
            zip.start_file(path, options).map_err(internal)?;
            zip.write_all(data).map_err(internal)?;
        }
        Ok(zip.finish().map_err(internal)?.into_inner())
    }).await.map_err(internal)??;

    // 3. store the archive under a path that survives the delete sweep, then verify it reads back
    let name = format!("Archiv/{}_{}.zip", app.today().format("%Y%m%d"), &uuid::Uuid::new_v4().to_string()[..8]);
    set(app, "Archiv speichern", 0, 1).await;
    let hash = storage::sha256(&archive);
    app.storage.put_overwrite(&name, "application/zip", archive).await.map_err(internal)?;
    app.storage.get(&name, &hash).await.map_err(internal)?; // must be readable before we delete anything

    // 4. delete the old files
    set(app, "Dateien löschen", 0, files.len() as u32).await;
    for (i, (path, _)) in files.iter().enumerate() {
        app.storage.delete(path).await.map_err(internal)?;
        set(app, "Dateien löschen", (i + 1) as u32, files.len() as u32).await;
    }

    // 5. empty the database
    set(app, "Datenbank leeren", 0, 1).await;
    sqlx::query(TRUNCATE).execute(&app.pool).await?;
    Ok(())
}
