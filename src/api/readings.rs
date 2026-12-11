use super::{Context, Role, User};
use crate::{billing, db, ocr::{open, suggest}, error::{Error, Result, conflict, invalid, not_found}, storage};
use axum::{Json, extract::{Multipart, State}, http::StatusCode};
use chrono::Days;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::time::Duration;
use uuid::Uuid;

/// End readings can be entered this many days before the period ends.
pub const OPEN_DAYS: u64 = 30;

struct Entry {
    meter: i32,
    kind: String,
    value: Decimal,
}

/// Digits and decimals that the meter can show.
pub fn fits(meter: &db::Meter, value: Decimal) -> bool {
    value >= Decimal::ZERO
        && value.normalize().scale() <= meter.decimals as u32
        && value < Decimal::from(10_i64.pow(meter.digits as u32))
}

async fn check(c: &Context, db: &mut PgConnection, period: &db::Period, e: &Entry) -> Result<db::Meter> {
    let meter = db::meters(db).await?.into_iter().find(|m| m.id == e.meter).ok_or_else(not_found)?;
    if c.role == Role::Tenant && meter.party != "tenant" {
        return Err(not_found());
    }
    if !fits(&meter, e.value) {
        return Err(invalid(format!(
            "Dieser Zähler zeigt {} Stellen vor und {} nach dem Komma.", meter.digits, meter.decimals
        )));
    }
    let readings: Vec<_> = db::readings(db, period.id).await?.into_iter().filter(|r| r.meter_id == meter.id).collect();
    match e.kind.as_str() {
        "start" => {
            if readings.iter().any(|r| r.kind == "start" && r.carried) {
                return Err(conflict("Der Anfangsstand stammt aus der letzten Abrechnung."));
            }
            // the first following value of the same device
            if readings.iter().find(|r| r.kind == "swap_out" || r.kind == "end").is_some_and(|r| r.value < e.value) {
                return Err(invalid("Der Anfangsstand ist höher als der spätere Zählerstand."));
            }
        }
        "end" => {
            if c.app.today() < period.end_on - Days::new(OPEN_DAYS) {
                return Err(conflict("Die Ablesung ist noch nicht geöffnet."));
            }
            let start = readings.iter().rev().find(|r| r.kind == "start" || r.kind == "swap_in")
                .ok_or_else(|| conflict("Bitte zuerst den Anfangsstand eintragen."))?;
            // a corrected start reading is newer than a swap, the swap still counts
            let base = readings.iter().rev().find(|r| r.kind == "swap_in").unwrap_or(start);
            if e.value < base.value {
                return Err(invalid("Der Zählerstand ist niedriger als der Anfangsstand."));
            }
        }
        _ => return Err(invalid("Unbekannte Ablesung.")),
    }
    Ok(meter)
}

pub async fn add(State(c): State<Context>, User(user): User, mut form: Multipart) -> Result<Json<Value>> {
    let bad = |_| invalid("Die Übertragung war unvollständig. Bitte erneut versuchen.");
    let (mut meter, mut kind, mut value, mut ocr, mut photo) = (None, None, None, None, None);
    while let Some(field) = form.next_field().await.map_err(bad)? {
        match field.name().unwrap_or("") {
            "meter" => meter = field.text().await.map_err(bad)?.parse().ok(),
            "kind" => kind = Some(field.text().await.map_err(bad)?),
            "value" => value = field.text().await.map_err(bad)?.parse().ok(),
            "ocr" => ocr = Some(field.text().await.map_err(bad)?.chars().take(40).collect::<String>()),
            "photo" => photo = Some(field.bytes().await.map_err(bad)?),
            _ => {}
        }
    }
    let photo = photo
        .filter(|p| p.starts_with(&[0xff, 0xd8, 0xff]))
        .ok_or_else(|| invalid("Bitte ein Foto des Zählers aufnehmen."))?;
    let entry = Entry {
        meter: meter.ok_or_else(not_found)?,
        kind: kind.ok_or_else(not_found)?,
        value: value.ok_or_else(|| invalid("Bitte den Zählerstand eintragen."))?,
    };

    // before the upload, so that mistakes leave no files behind
    let (period, target, tenancy) = {
        let mut db = c.app.pool.acquire().await?;
        let period = db::period(&mut db).await?.ok_or_else(|| conflict("Es ist noch kein Zeitraum eingerichtet."))?;
        let meter = check(&c, &mut db, &period, &entry).await?;
        let tenancy = db::tenancy(&mut db).await?.map(|t| t.id);
        (period, meter, tenancy)
    };

    let id = Uuid::new_v4();
    let dates = billing::folder(&period);
    let path = format!(
        "{0}/Fotos/{0}_{1}_{2}_{3}.jpg",
        dates,
        storage::file_name(&target.room),
        storage::file_name(&target.label),
        &id.to_string()[..8],
    );
    let hash = storage::sha256(&photo);
    c.app.storage.put(&path, "image/jpeg", photo.to_vec()).await?;

    let mut tx = c.app.pool.begin().await?;
    let current = db::lock_period(&mut tx).await?;
    if current.id != period.id {
        return Err(Error(StatusCode::CONFLICT, "Der Zeitraum wurde gerade abgerechnet.".into()));
    }
    check(&c, &mut tx, &current, &entry).await?;
    sqlx::query("insert into file (id, path, sha256, mime, party, tenancy_id) values ($1, $2, $3, 'image/jpeg', $4, $5)")
        .bind(id).bind(&path).bind(hash).bind(&target.party).bind(tenancy)
        .execute(&mut *tx).await?;
    sqlx::query("update reading set replaced = true where meter_id = $1 and period_id = $2 and kind = $3 and not replaced")
        .bind(entry.meter).bind(period.id).bind(&entry.kind)
        .execute(&mut *tx).await?;
    sqlx::query(
        "insert into reading (meter_id, period_id, kind, value, file_id, ocr, entered_by, entered_at)
         values ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(entry.meter).bind(period.id).bind(&entry.kind).bind(entry.value).bind(id).bind(ocr).bind(user).bind((c.app.now)())
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "file": id })))
}

/// Reads the digits of a cropped photo. Always succeeds, without a value the user types it.
pub async fn ocr(State(c): State<Context>, mut form: Multipart) -> Result<Json<Value>> {
    let bad = |_| invalid("Die Übertragung war unvollständig. Bitte erneut versuchen.");
    let (mut id, mut kind, mut photo) = (None, String::new(), None);
    while let Some(field) = form.next_field().await.map_err(bad)? {
        match field.name().unwrap_or("") {
            "meter" => id = field.text().await.map_err(bad)?.parse::<i32>().ok(),
            "kind" => kind = field.text().await.map_err(bad)?,
            "photo" => photo = Some(field.bytes().await.map_err(bad)?),
            _ => {}
        }
    }
    let photo = photo.ok_or_else(not_found)?;
    let (meter, start) = {
        let mut db = c.app.pool.acquire().await?;
        let meter = db::meters(&mut db).await?.into_iter()
            .find(|m| Some(m.id) == id && (c.role == Role::Landlord || m.party == "tenant"))
            .ok_or_else(not_found)?;
        let readings = match db::period(&mut db).await? {
            Some(period) if kind == "end" => db::readings(&mut db, period.id).await?,
            _ => vec![],
        };
        let own = || readings.iter().filter(|r| r.meter_id == meter.id);
        let start = own().rfind(|r| r.kind == "swap_in").or_else(|| own().find(|r| r.kind == "start")).map(|r| r.value);
        (meter, start)
    };
    let nothing = Json(json!({ "value": null }));
    let Some(model) = c.app.ocr.clone() else { return Ok(nothing) };
    let turn = c.app.ocr_turn.clone();
    let work = async move {
        let permit = turn.acquire_owned().await.map_err(|e| e.to_string())?;
        tokio::task::spawn_blocking(move || {
            // held until the work really ends, even after a timeout
            let _permit = permit;
            let guesses = model.read(&open(&photo)?, (meter.digits + meter.decimals) as usize)?;
            Ok::<_, String>(suggest(&meter, start, &guesses))
        })
        .await
        .map_err(|e| e.to_string())?
    };
    Ok(match tokio::time::timeout(Duration::from_secs(10), work).await {
        Ok(Ok(Some(s))) => Json(json!({ "value": s.value, "high": s.high })),
        Ok(Err(e)) => {
            tracing::warn!("ocr: {e}");
            nothing
        }
        _ => nothing,
    })
}
