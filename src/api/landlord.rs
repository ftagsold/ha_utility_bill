use super::{Context, User, download, readings::fits};
use crate::{
    billing, calc, db::{self, Entities},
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
        .route("/splits", put(set_splits))
        .route("/danger/reset", post(danger_reset))
        .route("/danger/progress", get(danger_progress))
        .route("/tenancy", put(edit_tenancy).post(new_tenancy))
        .route("/period", put(edit_period))
        .route("/rooms", post(add_room))
        .route("/rooms/{id}", put(edit_room).delete(delete_room))
        .route("/rooms/{id}/keep", post(keep_room))
        .route("/rooms/{id}/meters", post(add_meter))
        .route("/meters/{id}", put(edit_meter).delete(delete_meter))
        .route("/meters/{id}/swap", post(swap_meter))
        .route("/main-meters", post(add_main_meter))
        .route("/main-meters/{id}", put(edit_main_meter).delete(delete_main_meter))
        .route("/costs", post(add_cost))
        .route("/costs/{id}", put(edit_cost).delete(delete_cost))
        .route("/rates", post(set_rate))
        .route("/rates/{id}", delete(delete_rate))
        .route("/energy-readings", post(add_energy_reading))
        .route("/energy-readings/{id}", delete(delete_energy_reading))
        .route("/prices", put(set_price))
        .route("/prices/{from}", delete(delete_price))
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
    paid_override: Option<Decimal>,
}

async fn edit_period(State(c): State<Context>, Json(form): Json<PeriodForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    billing::check_period(period.start_on, form.end_on)?;
    sqlx::query("update period set end_on = $2, paid_override = $3 where id = $1")
        .bind(period.id).bind(form.end_on).bind(form.paid_override)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

#[derive(Deserialize)]
struct CostForm {
    name: String,
    key: String,
    tenant_units: Decimal,
    total_units: Decimal,
}

async fn add_cost(State(c): State<Context>, Json(f): Json<CostForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let id: i32 = sqlx::query_scalar("insert into cost_item (uid, period_id, name, key, tenant_units, total_units) values ($1, $2, $3, $4, $5, $6) returning id")
        .bind(Uuid::new_v4()).bind(period.id).bind(text(&f.name, "die Kostenart")?)
        .bind(text(&f.key, "den Verteilerschlüssel")?).bind(f.tenant_units).bind(f.total_units)
        .fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_cost(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<CostForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query("update cost_item set name = $3, key = $4, tenant_units = $5, total_units = $6 where id = $1 and period_id = $2")
        .bind(id).bind(period.id).bind(text(&f.name, "die Kostenart")?)
        .bind(text(&f.key, "den Verteilerschlüssel")?).bind(f.tenant_units).bind(f.total_units)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct MainMeterForm {
    #[serde(default)]
    name: String,
    party: String,
    #[serde(default)]
    entity: Option<String>,
    split: calc::Split,
    digits: i32,
    decimals: i32,
}

async fn add_main_meter(State(c): State<Context>, Json(f): Json<MainMeterForm>) -> Done {
    valid_split(&f.split)?;
    if f.party != "tenant" && f.party != "landlord" {
        return Err(invalid("Bitte Mieter oder Vermieter wählen."));
    }
    let entity = f.entity.filter(|e| !e.is_empty());
    let mut tx = c.app.pool.begin().await?;
    let id: i32 = sqlx::query_scalar(
        "insert into meter (room_id, water, digits, decimals, name, main, party, entity, main_split)
         values (null, 'cold', $1, $2, $3, true, $4, $5, $6) returning id",
    ).bind(f.digits).bind(f.decimals).bind(short(&f.name)?).bind(&f.party).bind(entity).bind(Sql(f.split))
        .fetch_one(&mut *tx).await?;
    // the only main meter: every room meter belongs to it, nothing to choose
    sqlx::query(
        "update meter set main_id = $1 where not main and main_id is null and not hidden
           and (select count(*) from meter where main and not hidden) = 1",
    ).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_main_meter(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<MainMeterForm>) -> Done {
    valid_split(&f.split)?;
    if f.party != "tenant" && f.party != "landlord" {
        return Err(invalid("Bitte Mieter oder Vermieter wählen."));
    }
    let entity = f.entity.filter(|e| !e.is_empty());
    changed(sqlx::query("update meter set name = $2, party = $3, entity = $4, main_split = $5, digits = $6, decimals = $7 where id = $1 and main")
        .bind(id).bind(short(&f.name)?).bind(&f.party).bind(entity).bind(Sql(f.split)).bind(f.digits).bind(f.decimals)
        .execute(&c.app.pool).await?)
}

async fn delete_main_meter(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    sqlx::query("update meter set main_id = null where main_id = $1").bind(id).execute(&mut *tx).await?;
    let result = sqlx::query("delete from meter where id = $1 and main").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

async fn delete_cost(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let uid: Option<uuid::Uuid> = sqlx::query_scalar("select uid from cost_item where id = $1 and period_id = $2")
        .bind(id).bind(period.id).fetch_optional(&mut *tx).await?;
    let uid = uid.ok_or_else(not_found)?;
    // a cost that was billed or already carries a correction must stay for the record
    let target = format!("fixed:{uid}");
    let used: bool = sqlx::query_scalar(
        "select exists(select 1 from correction where period_id = $1 and target = $2)
             or exists(select 1 from bill where figures -> 'lines' @> jsonb_build_array(jsonb_build_object('id', $2::text)))",
    ).bind(period.id).bind(&target).fetch_one(&mut *tx).await?;
    if used {
        return Err(conflict("Zu dieser Kostenart gibt es schon eine Korrektur oder Abrechnung. Sie lässt sich nicht mehr löschen."));
    }
    let result = sqlx::query("delete from cost_item where id = $1 and period_id = $2").bind(id).bind(period.id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct RateForm {
    /// A cost of the open period, None for water and sewage.
    cost_id: Option<i32>,
    from_on: NaiveDate,
    /// Months one amount covers.
    every: i32,
    amount: Decimal,
}

/// A new amount, valid until the next one. The same day again replaces it. Billed periods keep theirs, only the
/// very first amount of a cost may start earlier.
async fn set_rate(State(c): State<Context>, Json(f): Json<RateForm>) -> Done {
    if f.amount < Decimal::ZERO || f.amount.normalize().scale() > 2 {
        return Err(invalid("Bitte einen gültigen Betrag eintragen."));
    }
    if ![1, 3, 12].contains(&f.every) {
        return Err(invalid("Bitte monatlich, vierteljährlich oder jährlich wählen."));
    }
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let uid: Option<Uuid> = match f.cost_id {
        Some(id) => Some(
            sqlx::query_scalar("select uid from cost_item where id = $1 and period_id = $2")
                .bind(id).bind(period.id).fetch_optional(&mut *tx).await?.ok_or_else(not_found)?,
        ),
        None => None,
    };
    let own = db::rates_of(&db::rates(&mut tx).await?, uid);
    if f.from_on < period.start_on && !own.is_empty() {
        return Err(invalid(format!("Ein neuer Betrag kann frühestens ab {} gelten.", period.start_on.format("%d.%m.%Y"))));
    }
    sqlx::query("delete from rate where cost_uid is not distinct from $1 and from_on = $2").bind(uid).bind(f.from_on).execute(&mut *tx).await?;
    sqlx::query("insert into rate (cost_uid, from_on, every, amount) values ($1, $2, $3, $4)")
        .bind(uid).bind(f.from_on).bind(f.every).bind(f.amount)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

/// Only amounts of the open period, or the only one there is.
async fn delete_rate(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query(
        "delete from rate r where id = $1 and (from_on >= $2
           or not exists(select 1 from rate o where o.cost_uid is not distinct from r.cost_uid and o.id <> r.id))",
    ).bind(id).bind(period.start_on).execute(&mut *tx).await?;
    tx.commit().await?;
    if result.rows_affected() == 0 {
        return Err(conflict("Dieser Betrag gehört zu einer erstellten Abrechnung. Bitte stattdessen einen neuen Betrag eintragen."));
    }
    done()
}

#[derive(Deserialize)]
struct EnergyReadingForm {
    source: String,
    kind: String,
    /// Only for readings in between.
    day: Option<NaiveDate>,
    value: Decimal,
}

/// A meter read by hand. A second reading of the same kind and day replaces the first.
async fn add_energy_reading(State(c): State<Context>, User(user): User, Json(f): Json<EnergyReadingForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    if !db::settings(&mut tx).await?.entities.is_manual(&f.source) {
        return Err(invalid("Dieser Stromzähler wird nicht von Hand abgelesen."));
    }
    if f.value < Decimal::ZERO || f.value.normalize().scale() > 3 {
        return Err(invalid("Bitte einen gültigen Zählerstand eintragen."));
    }
    let day = match (f.kind.as_str(), f.day) {
        ("start", _) => period.start_on,
        ("end", _) => period.end_on + chrono::Days::new(1),
        ("interim", Some(day)) if day > period.start_on && day <= period.end_on => day,
        ("interim", _) => return Err(invalid("Ein Zwischenstand muss innerhalb des Zeitraums liegen.")),
        _ => return Err(invalid("Unbekannte Ablesung.")),
    };
    let readings: Vec<_> = db::energy_readings(&mut tx, period.id).await?.into_iter().filter(|r| r.source == f.source).collect();
    if readings.iter().any(|r| r.kind == f.kind && r.day == f.day.filter(|_| f.kind == "interim") && r.carried) {
        return Err(conflict("Der Anfangsstand kommt aus der letzten Abrechnung und bleibt so."));
    }
    // the meter only counts up
    let points = billing::points(&mut tx, &period, &f.source).await?;
    let others = points.iter().filter(|p| p.day != day);
    if others.clone().any(|p| (p.day < day && p.value > f.value) || (p.day > day && p.value < f.value)) {
        return Err(invalid("Der Zählerstand passt nicht zu den anderen Ablesungen, ein Stromzähler zählt nur vorwärts."));
    }
    sqlx::query("delete from energy_reading where period_id = $1 and source = $2 and kind = $3 and day is not distinct from $4")
        .bind(period.id).bind(&f.source).bind(&f.kind).bind(f.day.filter(|_| f.kind == "interim"))
        .execute(&mut *tx).await?;
    sqlx::query("insert into energy_reading (period_id, source, kind, day, value, entered_by, entered_at) values ($1, $2, $3, $4, $5, $6, $7)")
        .bind(period.id).bind(&f.source).bind(&f.kind).bind(f.day.filter(|_| f.kind == "interim")).bind(f.value).bind(&user).bind((c.app.now)())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

async fn delete_energy_reading(State(c): State<Context>, Path(id): Path<i32>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let result = sqlx::query("delete from energy_reading where id = $1 and period_id = $2 and not carried")
        .bind(id).bind(period.id).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct PriceForm {
    from_on: NaiveDate,
    /// Per kWh.
    price: Decimal,
}

/// Price of the meters read by hand. Billed periods keep theirs.
async fn set_price(State(c): State<Context>, Json(f): Json<PriceForm>) -> Done {
    if f.price < Decimal::ZERO || f.price > Decimal::TEN {
        return Err(invalid("Unplausibler Strompreis, bitte in € pro kWh eintragen."));
    }
    let mut tx = c.app.pool.begin().await?;
    if db::settings(&mut tx).await?.entities.auto_price() {
        return Err(invalid("Der Strompreis kommt aus Home Assistant und wird automatisch gepflegt."));
    }
    let period = db::lock_period(&mut tx).await?;
    if f.from_on > period.start_on && calc::price_at(&db::prices(&mut tx).await?, period.start_on).is_none() {
        return Err(invalid(format!("Der erste Preis muss spätestens ab {} gelten.", period.start_on.format("%d.%m.%Y"))));
    }
    sqlx::query("insert into energy_price values ($1, $2) on conflict (from_on) do update set price = excluded.price")
        .bind(f.from_on.max(period.start_on)).bind(f.price)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    done()
}

async fn delete_price(State(c): State<Context>, Path(from): Path<NaiveDate>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    if db::settings(&mut tx).await?.entities.auto_price() {
        return Err(invalid("Der Strompreis kommt aus Home Assistant und wird automatisch gepflegt."));
    }
    let period = db::lock_period(&mut tx).await?;
    if from < period.start_on {
        return Err(conflict("Dieser Preis gehört zu einer erstellten Abrechnung."));
    }
    let result = sqlx::query("delete from energy_price where from_on = $1").bind(from).execute(&mut *tx).await?;
    tx.commit().await?;
    changed(result)
}

#[derive(Deserialize)]
struct CorrectionForm {
    /// Bill line to adjust: heating, hot_water, household, water, or fixed:<uuid>.
    target: String,
    /// Only electricity corrections carry kWh; zero otherwise.
    #[serde(default)]
    kwh: Decimal,
    cost: Decimal,
    note: String,
}

async fn add_correction(State(c): State<Context>, Json(f): Json<CorrectionForm>) -> Done {
    let mut tx = c.app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let fixed: Vec<String> = db::costs(&mut tx, period.id).await?.iter().map(|c| format!("fixed:{}", c.uid)).collect();
    if !matches!(f.target.as_str(), "heating" | "hot_water" | "household" | "water") && !fixed.contains(&f.target) {
        return Err(invalid("Unbekannte Kostenart für die Korrektur."));
    }
    sqlx::query("insert into correction (period_id, target, kwh, cost, note) values ($1, $2, $3, $4, $5)")
        .bind(period.id).bind(&f.target).bind(f.kwh).bind(f.cost).bind(text(&f.note, "den Grund")?)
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
    /// Sub-meters: the main meter this one belongs to (null to unassign).
    #[serde(default)]
    main_id: Option<i32>,
}

async fn add_meter(State(c): State<Context>, Path(room): Path<i32>, Json(f): Json<MeterForm>) -> Done {
    // no main meter picked but only one exists: that one
    let id: i32 = sqlx::query_scalar(
        "insert into meter (room_id, water, digits, decimals, name, main_id)
         values ($1, $2, $3, $4, $5, coalesce($6, (select min(id) from meter where main and not hidden having count(*) = 1)))
         returning id",
    )
        .bind(room).bind(f.water).bind(f.digits).bind(f.decimals).bind(short(&f.name)?).bind(f.main_id)
        .fetch_one(&c.app.pool).await?;
    Ok(Json(json!({ "id": id })))
}

async fn edit_meter(State(c): State<Context>, Path(id): Path<i32>, Json(f): Json<MeterForm>) -> Done {
    changed(sqlx::query("update meter set digits = $2, decimals = $3, name = $4, main_id = $5 where id = $1 and not hidden")
        .bind(id).bind(f.digits).bind(f.decimals).bind(short(&f.name)?).bind(f.main_id)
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
struct SplitForm {
    pump_split: calc::Split,
}

fn valid_split(s: &calc::Split) -> Result<()> {
    if s.total_units <= Decimal::ZERO || s.tenant_units < Decimal::ZERO || s.tenant_units > s.total_units {
        return Err(invalid("Ungültiger Verteilerschlüssel."));
    }
    Ok(())
}

#[derive(Deserialize)]
struct ResetForm {
    confirm: String,
}

/// Danger zone: archive everything and reset the system to empty. Irreversible.
async fn danger_reset(State(c): State<Context>, Json(f): Json<ResetForm>) -> Done {
    crate::danger::start(&c.app, &f.confirm).await?;
    done()
}

async fn danger_progress(State(c): State<Context>) -> Result<Json<crate::Progress>> {
    Ok(Json(c.app.reset.lock().await.clone()))
}

/// How the heat-pump rest is shared with the tenant.
async fn set_splits(State(c): State<Context>, Json(f): Json<SplitForm>) -> Done {
    valid_split(&f.pump_split)?;
    sqlx::query(
        "insert into settings (data) values (jsonb_build_object('pump_split', $1::jsonb))
         on conflict (id) do update set data = settings.data || excluded.data",
    ).bind(Sql(f.pump_split)).execute(&c.app.pool).await?;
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
    let name = format!("{}_Entwurf.pdf", billing::folder(&period));
    Ok(download("application/pdf", &name, p.pdf))
}

async fn create_bill(State(c): State<Context>, User(user): User, Json(q): Json<billing::Request>) -> Done {
    let id = billing::create(&c.app, q, &user).await?;
    Ok(Json(json!({ "id": id })))
}
