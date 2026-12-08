use super::{Context, User, download, readings::fits};
use crate::{
    billing, db::{self, Entities},
    energy,
    pdf::Landlord,
    error::{Result, conflict, invalid, not_found},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::IntoResponse,
    routing::{delete, get, post, put},
};
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, types::Json as Sql};
use uuid::Uuid;

type Done = Result<Json<Value>>;

fn done() -> Done {
    Ok(Json(json!({})))
}

pub fn router() -> Router<Context> {
    Router::new()
        .route("/setup", post(setup))
        .route("/settings", put(settings))
        .route("/tenancy", put(edit_tenancy).post(new_tenancy))
        .route("/period", put(edit_period))
        .route("/rooms", post(add_room))
        .route("/rooms/{id}", put(edit_room).delete(delete_room))
        .route("/rooms/{id}/keep", post(keep_room))
        .route("/rooms/{id}/meters", post(add_meter))
        .route("/meters/{id}", put(edit_meter).delete(delete_meter))
        .route("/meters/{id}/swap", post(swap_meter))
        .route("/costs", post(add_cost))
        .route("/costs/{id}", put(edit_cost).delete(delete_cost))
        .route("/corrections", post(add_correction))
        .route("/corrections/{id}", delete(delete_correction))
        .route("/down-payments", put(set_down_payment))
        .route("/holds/{id}", post(resolve_hold))
        .route("/energy", post(push_energy))
        .route("/entities", get(entities).put(set_entities))
        .route("/bill", post(create_bill))
        .route("/bill/draft", get(draft))
}

fn text(value: &str, what: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 200 {
        return Err(invalid(format!("Bitte {what} eintragen.")));
    }
    Ok(value.into())
}

/// May be empty.
fn short(value: &str) -> Result<String> {
    if value.trim().is_empty() { Ok(String::new()) } else { text(value, "einen kürzeren Namen") }
}

fn changed(result: sqlx::postgres::PgQueryResult) -> Done {
    if result.rows_affected() == 0 { Err(not_found()) } else { done() }
}

// ---- people ----

#[derive(Deserialize)]
struct TenancyForm {
    name: String,
    lines: Vec<String>,
    salutation: String,
}

#[derive(Deserialize)]
struct Setup {
    tenancy: TenancyForm,
    start_on: NaiveDate,
    end_on: Option<NaiveDate>,
    down_payment: Decimal,
}

async fn insert_tenancy(db: &mut PgConnection, form: &TenancyForm, from: NaiveDate, down_payment: Decimal) -> Result<()> {
    let id: i32 = sqlx::query_scalar("insert into tenancy (name, lines, salutation) values ($1, $2, $3) returning id")
        .bind(text(&form.name, "den Namen")?).bind(&form.lines).bind(text(&form.salutation, "die Anrede")?)
        .fetch_one(&mut *db).await?;
    sqlx::query("insert into down_payment values ($1, $2, $3)")
        .bind(id).bind(from.with_day(1)).bind(down_payment)
        .execute(db).await?;
    Ok(())
}

async fn setup(State(c): State<Context>, Json(form): Json<Setup>) -> Done {
    let end = form.end_on.unwrap_or_else(|| billing::year_end(form.start_on));
    billing::check_period(form.start_on, end)?;
    let mut tx = c.app.pool.begin().await?;
    if db::period(&mut tx).await?.is_some() {
        return Err(conflict("Es ist schon alles eingerichtet."));
    }
    insert_tenancy(&mut tx, &form.tenancy, form.start_on, form.down_payment).await?;
    sqlx::query("insert into period (start_on, end_on) values ($1, $2)").bind(form.start_on).bind(end).execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

#[derive(Deserialize)]
struct SettingsForm {
    landlord: Landlord,
}

async fn settings(State(c): State<Context>, Json(form): Json<SettingsForm>) -> Done {
    sqlx::query(
        "insert into settings (data) values (jsonb_build_object('landlord', $1::jsonb))
         on conflict (id) do update set data = settings.data || excluded.data",
    ).bind(Sql(form.landlord)).execute(&c.app.pool).await?;
    done()
}

async fn edit_tenancy(State(c): State<Context>, Json(form): Json<TenancyForm>) -> Done {
    changed(sqlx::query("update tenancy set name = $1, lines = $2, salutation = $3 where current")
        .bind(text(&form.name, "den Namen")?).bind(&form.lines).bind(text(&form.salutation, "die Anrede")?)
        .execute(&c.app.pool).await?)
}

#[derive(Deserialize)]
struct NewTenancy {
    tenancy: TenancyForm,
    down_payment: Decimal,
}

/// Only right after a bill, so that no period contains two tenants.
async fn new_tenancy(State(c): State<Context>, Json(form): Json<NewTenancy>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let old = db::tenancy(&mut tx).await?.ok_or_else(not_found)?;
    let billed = db::bills(&mut tx).await?.first().is_some_and(|b| b.tenancy_id == old.id);
    let entered = db::readings(&mut tx, period.id).await?.iter().any(|r| r.kind != "start" && !r.carried);
    if !billed || entered {
        return Err(conflict("Bitte zuerst den bisherigen Mieter abrechnen: Ende des Zeitraums auf den Auszug legen und die Abrechnung erstellen."));
    }
    sqlx::query("update tenancy set current = false where current").execute(&mut *tx).await?;
    insert_tenancy(&mut tx, &form.tenancy, period.start_on, form.down_payment).await?;
    tx.commit().await?;
    done()
}

// ---- period and costs ----

#[derive(Deserialize)]
struct PeriodForm {
    end_on: NaiveDate,
    water_invoice: Option<Decimal>,
    paid_override: Option<Decimal>,
}

async fn edit_period(State(c): State<Context>, Json(form): Json<PeriodForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    billing::check_period(period.start_on, form.end_on)?;
    sqlx::query("update period set end_on = $2, water_invoice = $3, paid_override = $4 where id = $1")
        .bind(period.id).bind(form.end_on).bind(form.water_invoice).bind(form.paid_override)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

#[derive(Deserialize)]
struct CostForm {
    name: String,
    amount: Option<Decimal>,
    key: String,
    tenant_units: Decimal,
    total_units: Decimal,
}

async fn add_cost(State(c): State<Context>, Json(f): Json<CostForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    sqlx::query("insert into cost_item (uid, period_id, name, amount, key, tenant_units, total_units) values ($1, $2, $3, $4, $5, $6, $7)")
        .bind(Uuid::new_v4()).bind(period.id).bind(text(&f.name, "die Kostenart")?).bind(f.amount)
        .bind(text(&f.key, "den Verteilerschlüssel")?).bind(f.tenant_units).bind(f.total_units)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

async fn edit_cost(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<CostForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query("update cost_item set name = $3, amount = $4, key = $5, tenant_units = $6, total_units = $7 where id = $1 and period_id = $2")
        .bind(id).bind(period.id).bind(text(&f.name, "die Kostenart")?).bind(f.amount)
        .bind(text(&f.key, "den Verteilerschlüssel")?).bind(f.tenant_units).bind(f.total_units)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

async fn delete_cost(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query("delete from cost_item where id = $1 and period_id = $2").bind(id).bind(period.id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct CorrectionForm {
    source: String,
    kwh: Decimal,
    cost: Decimal,
    note: String,
}

async fn add_correction(State(c): State<Context>, Json(f): Json<CorrectionForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    sqlx::query("insert into correction (period_id, source, kwh, cost, note) values ($1, $2, $3, $4, $5)")
        .bind(period.id).bind(f.source).bind(f.kwh).bind(f.cost).bind(text(&f.note, "den Grund")?)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

async fn delete_correction(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query("delete from correction where id = $1 and period_id = $2").bind(id).bind(period.id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct DownPaymentForm {
    month: NaiveDate,
    amount: Decimal,
}

async fn set_down_payment(State(c): State<Context>, Json(f): Json<DownPaymentForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    // billed months stay as they were
    if f.month.day() != 1 || f.month < period.start_on.with_day(1).expect("every month has a first day") {
        return Err(invalid("Die Vorauszahlung muss mit einem Monat des laufenden Zeitraums oder später beginnen."));
    }
    let tenancy = db::tenancy(&mut tx).await?.ok_or_else(not_found)?;
    sqlx::query("insert into down_payment values ($1, $2, $3) on conflict (tenancy_id, month) do update set amount = excluded.amount")
        .bind(tenancy.id).bind(f.month).bind(f.amount)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

// ---- rooms and meters ----

fn one() -> u8 {
    1
}

#[derive(Deserialize)]
struct RoomForm {
    name: String,
    party: String,
    #[serde(default)]
    position: i32,
    /// How many meters a new room gets.
    #[serde(default = "one")]
    cold: u8,
    #[serde(default = "one")]
    warm: u8,
}

async fn add_room(State(c): State<Context>, Json(f): Json<RoomForm>) -> Done {
    if f.cold > 9 || f.warm > 9 {
        return Err(invalid("So viele Zähler sind nicht möglich."));
    }
    let mut tx = c.app.pool.begin().await?;
    let id: i32 = sqlx::query_scalar("insert into room (name, party, position) values ($1, $2, $3) returning id")
        .bind(text(&f.name, "den Namen")?).bind(f.party).bind(f.position)
        .fetch_one(&mut *tx).await?;
    for (water, count) in [("cold", f.cold), ("warm", f.warm)] {
        for _ in 0..count {
            // the usual size, can be changed
            sqlx::query("insert into meter (room_id, water, digits, decimals) values ($1, $2, 5, 3)")
                .bind(id).bind(water).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

/// The party is fixed: photos and readings already belong to somebody.
async fn edit_room(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<RoomForm>) -> Done {
    changed(sqlx::query("update room set name = $2, position = $3 where id = $1")
        .bind(id).bind(text(&f.name, "den Namen")?).bind(f.position)
        .execute(&c.app.pool).await?)
}

#[derive(Deserialize)]
struct Removal {
    /// Without billing what was used in this period.
    #[serde(default)]
    now: bool,
}

/// Takes meters away at once. Those of old bills stay in the database, out of sight.
async fn drop_meters(db: &mut PgConnection, meters: &[i32]) -> Result<()> {
    sqlx::query(
        "delete from meter where id = any($1) and not exists(
           select 1 from reading r join period p on p.id = r.period_id where r.meter_id = meter.id and p.closed)",
    ).bind(meters).execute(&mut *db).await?;
    sqlx::query("update meter set hidden = true where id = any($1)").bind(meters).execute(db).await?;
    Ok(())
}

/// A room with readings is billed one last time, unless it should go at once.
async fn delete_room(State(c): State<Context>, Path(id): Path<i32>, Query(removal): Query<Removal>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    sqlx::query("select 1 from period where not closed for update").execute(&mut *tx).await?;
    let meters: Vec<(i32, bool)> = sqlx::query_as(
        "select id, exists(select 1 from reading where meter_id = meter.id) from meter where room_id = $1 and not hidden",
    ).bind(id).fetch_all(&mut *tx).await?;
    let result = if !removal.now && meters.iter().any(|m| m.1) {
        let unread: Vec<i32> = meters.iter().filter(|m| !m.1).map(|m| m.0).collect();
        drop_meters(&mut tx, &unread).await?;
        sqlx::query("update meter set retired = true where room_id = $1 and not hidden").bind(id).execute(&mut *tx).await?;
        sqlx::query("update room set retired = true where id = $1 and not hidden").bind(id).execute(&mut *tx).await?
    } else {
        drop_meters(&mut tx, &meters.iter().map(|m| m.0).collect::<Vec<_>>()).await?;
        let billed: bool = sqlx::query_scalar("select exists(select 1 from meter where room_id = $1)").bind(id).fetch_one(&mut *tx).await?;
        let query = if billed { "update room set hidden = true where id = $1 and not hidden" } else { "delete from room where id = $1" };
        sqlx::query(query).bind(id).execute(&mut *tx).await?
    };
    tx.commit().await?;
    changed(result)
}

async fn keep_room(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    sqlx::query("select 1 from period where not closed for update").execute(&mut *tx).await?;
    sqlx::query("update meter set retired = false where room_id = $1 and not hidden").bind(id).execute(&mut *tx).await?;
    let result = sqlx::query("update room set retired = false where id = $1 and not hidden").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct MeterForm {
    #[serde(default)]
    water: String,
    #[serde(default)]
    name: String,
    digits: i32,
    decimals: i32,
}

async fn add_meter(State(c): State<Context>, Path(room): Path<i32>, Json(f): Json<MeterForm>) -> Done {
    let id: i32 = sqlx::query_scalar("insert into meter (room_id, water, digits, decimals, name) values ($1, $2, $3, $4, $5) returning id")
        .bind(room).bind(f.water).bind(f.digits).bind(f.decimals).bind(short(&f.name)?)
        .fetch_one(&c.app.pool).await?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_meter(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<MeterForm>) -> Done {
    changed(sqlx::query("update meter set digits = $2, decimals = $3, name = $4 where id = $1 and not hidden")
        .bind(id).bind(f.digits).bind(f.decimals).bind(short(&f.name)?)
        .execute(&c.app.pool).await?)
}

/// A meter with readings is billed one last time unless it should go at once, one without simply disappears.
async fn delete_meter(State(c): State<Context>, Path(id): Path<i32>, Query(removal): Query<Removal>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    sqlx::query("select 1 from period where not closed for update").execute(&mut *tx).await?;
    let used: bool = sqlx::query_scalar("select exists(select 1 from reading where meter_id = $1)").bind(id).fetch_one(&mut *tx).await?;
    if removal.now {
        drop_meters(&mut tx, &[id]).await?;
        tx.commit().await?;
        return done();
    }
    let result = if used {
        sqlx::query("update meter set retired = not retired where id = $1 and not hidden").bind(id).execute(&mut *tx).await?
    } else {
        sqlx::query("delete from meter where id = $1").bind(id).execute(&mut *tx).await?
    };
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct Swap {
    old_end: Decimal,
    new_start: Decimal,
    digits: i32,
    decimals: i32,
}

async fn swap_meter(State(c): State<Context>, User(user): User, Path(id): Path<i32>, Json(f): Json<Swap>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let mut meter = db::meters(&mut tx).await?.into_iter().find(|m| m.id == id).ok_or_else(not_found)?;
    let readings: Vec<_> = db::readings(&mut tx, period.id).await?.into_iter().filter(|r| r.meter_id == id).collect();
    let base = readings.iter().rev().find(|r| r.kind == "swap_in")
        .or_else(|| readings.iter().find(|r| r.kind == "start"))
        .ok_or_else(|| conflict("Bitte zuerst den Anfangsstand eintragen."))?;
    if readings.iter().any(|r| r.kind == "end") {
        return Err(conflict("Für diesen Zähler gibt es schon einen Endstand."));
    }
    let old_fits = fits(&meter, f.old_end);
    (meter.digits, meter.decimals) = (f.digits.clamp(1, 9), f.decimals.clamp(0, 4));
    if f.old_end < base.value || !old_fits || !fits(&meter, f.new_start) {
        return Err(invalid("Die Zählerstände passen nicht zum Zähler."));
    }
    for (kind, value) in [("swap_out", f.old_end), ("swap_in", f.new_start)] {
        sqlx::query("insert into reading (meter_id, period_id, kind, value, entered_by, entered_at) values ($1, $2, $3, $4, $5, $6)")
            .bind(id).bind(period.id).bind(kind).bind(value).bind(&user).bind((c.app.now)())
            .execute(&mut *tx).await?;
    }
    sqlx::query("update meter set digits = $2, decimals = $3 where id = $1")
        .bind(id).bind(f.digits).bind(f.decimals).execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

// ---- electricity ----

async fn push_energy(State(c): State<Context>, Json(p): Json<energy::Push>) -> Done {
    energy::push(&c.app, p).await?;
    done()
}

/// What Home Assistant should report.
async fn entities(State(c): State<Context>) -> Result<Json<Entities>> {
    Ok(Json(db::settings(&mut *c.app.pool.acquire().await?).await?.entities))
}

async fn set_entities(State(c): State<Context>, Json(form): Json<Entities>) -> Done {
    energy::configure(&c.app, form).await?;
    done()
}

#[derive(Deserialize)]
struct Resolve {
    kwh: Decimal,
}

async fn resolve_hold(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<Resolve>) -> Done {
    energy::resolve(&c.app, id, f.kwh).await?;
    done()
}

// ---- bill ----

async fn draft(State(c): State<Context>, Query(q): Query<billing::Request>) -> Result<impl IntoResponse> {
    let mut db = c.app.pool.acquire().await?;
    let period = db::period(&mut db).await?.ok_or_else(not_found)?;
    let p = billing::prepare(&c.app, &mut db, &period, &q, true).await?;
    Ok(download("application/pdf", "Entwurf.pdf", p.pdf))
}

async fn create_bill(State(c): State<Context>, User(user): User, Json(q): Json<billing::Request>) -> Done {
    let id = billing::create(&c.app, q, &user).await?;
    Ok(Json(json!({ "id": id })))
}
