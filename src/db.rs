//! Rows and queries shared by several handlers.

use crate::{calc::{Figures, DownPayment}, error::{Result, conflict}, pdf::{Landlord, Monthly, NewDownPayment}};
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub landlord: Landlord,
    pub entities: Entities,
}

/// Where the numbers come from in Home Assistant, chosen in the panel. Several meters add up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entities {
    /// Price of electricity per kWh.
    pub price: String,
    pub heating: Vec<String>,
    pub hot_water: Vec<String>,
    /// Household electricity of the tenants, empty until they have a meter.
    pub household: Vec<String>,
    /// Electricity of the landlord, only shown.
    pub landlord: Vec<String>,
}

impl Entities {
    /// Every meter with the source it counts for.
    pub fn meters(&self) -> impl Iterator<Item = (&'static str, &String)> {
        [("heating", &self.heating), ("hot_water", &self.hot_water), ("household", &self.household), ("landlord", &self.landlord)]
            .into_iter()
            .flat_map(|(source, list)| list.iter().map(move |entity| (source, entity)))
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Seen {
    pub source: String,
    pub entity: String,
    pub seen: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Tenancy {
    pub id: i32,
    pub name: String,
    pub lines: Vec<String>,
    pub salutation: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Period {
    pub id: i32,
    pub start_on: NaiveDate,
    pub end_on: NaiveDate,
    pub water_invoice: Option<Decimal>,
    pub paid_override: Option<Decimal>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Meter {
    pub id: i32,
    pub room_id: i32,
    pub room: String,
    pub party: String,
    pub water: String,
    pub name: String,
    /// "Kaltwasser", with a number or name if needed.
    #[sqlx(default)]
    pub label: String,
    /// What sets it apart from other meters of the room, may be empty.
    #[sqlx(skip)]
    #[serde(skip)]
    pub suffix: String,
    pub digits: i32,
    pub decimals: i32,
    pub retired: bool,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Reading {
    pub meter_id: i32,
    pub kind: String,
    pub value: Decimal,
    pub file_id: Option<Uuid>,
    pub carried: bool,
    pub entered_by: String,
    pub entered_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CostItem {
    pub id: i32,
    pub uid: Uuid,
    pub name: String,
    pub amount: Option<Decimal>,
    pub key: String,
    pub tenant_units: Decimal,
    pub total_units: Decimal,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CorrectionRow {
    pub id: i32,
    pub source: String,
    pub kwh: Decimal,
    pub cost: Decimal,
    pub note: String,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Hold {
    pub id: i32,
    pub source: String,
    pub entity: String,
    pub raw: Decimal,
    pub last: Decimal,
    pub since: DateTime<Utc>,
}

#[derive(FromRow)]
pub struct BillRow {
    pub id: i32,
    pub tenancy_id: i32,
    pub figures: Json<Figures>,
    pub monthly: Json<Monthly>,
    pub down_payment: Json<NewDownPayment>,
    pub created_at: DateTime<Utc>,
}

pub async fn settings(db: &mut PgConnection) -> Result<Settings> {
    let data: Option<Json<Settings>> = sqlx::query_scalar("select data from settings").fetch_optional(db).await?;
    Ok(data.map(|d| d.0).unwrap_or_default())
}

pub async fn tenancy(db: &mut PgConnection) -> Result<Option<Tenancy>> {
    Ok(sqlx::query_as("select id, name, lines, salutation from tenancy where current").fetch_optional(db).await?)
}

pub async fn period(db: &mut PgConnection) -> Result<Option<Period>> {
    Ok(sqlx::query_as("select * from period where not closed").fetch_optional(db).await?)
}

/// Locks the open period, so that no bill is created while data changes, and the other way round.
pub async fn lock_period(db: &mut PgConnection) -> Result<Period> {
    sqlx::query_as("select * from period where not closed for update")
        .fetch_optional(db).await?
        .ok_or_else(|| conflict("Es ist noch kein Zeitraum eingerichtet."))
}

pub async fn meters(db: &mut PgConnection) -> Result<Vec<Meter>> {
    let mut meters: Vec<Meter> = sqlx::query_as(
        "select m.id, m.room_id, r.name room, r.party, m.water, m.name, m.digits, m.decimals, m.retired
         from meter m join room r on r.id = m.room_id
         where not m.hidden order by r.party desc, r.position, r.id, m.water, m.id",
    ).fetch_all(db).await?;
    let groups: Vec<(i32, String)> = meters.iter().map(|m| (m.room_id, m.water.clone())).collect();
    for (i, m) in meters.iter_mut().enumerate() {
        let several = groups.iter().filter(|g| **g == groups[i]).count() > 1;
        let number = groups[..=i].iter().filter(|g| **g == groups[i]).count();
        m.suffix = match (m.name.is_empty(), several) {
            (false, _) => m.name.clone(),
            (true, true) => format!("Zähler {number}"),
            (true, false) => String::new(),
        };
        let water = if m.water == "cold" { "Kaltwasser" } else { "Warmwasser" };
        m.label = match (m.name.is_empty(), several) {
            (false, _) => format!("{water} {}", m.name),
            (true, true) => format!("{water} {number}"),
            (true, false) => water.into(),
        };
    }
    Ok(meters)
}

/// Oldest first, so that replaced meters form their segments in order.
pub async fn readings(db: &mut PgConnection, period: i32) -> Result<Vec<Reading>> {
    Ok(sqlx::query_as(
        "select meter_id, kind, value, file_id, carried, entered_by, entered_at
         from reading where period_id = $1 and not replaced order by id",
    ).bind(period).fetch_all(db).await?)
}

pub async fn costs(db: &mut PgConnection, period: i32) -> Result<Vec<CostItem>> {
    Ok(sqlx::query_as("select id, uid, name, amount, key, tenant_units, total_units from cost_item where period_id = $1 order by id")
        .bind(period).fetch_all(db).await?)
}

pub async fn corrections(db: &mut PgConnection, period: i32) -> Result<Vec<CorrectionRow>> {
    Ok(sqlx::query_as("select id, source, kwh, cost, note from correction where period_id = $1 order by id")
        .bind(period).fetch_all(db).await?)
}

pub async fn holds(db: &mut PgConnection) -> Result<Vec<Hold>> {
    Ok(sqlx::query_as(
        "select h.id, h.source, h.entity, h.raw, s.raw last, h.since
         from energy_hold h join energy_state s using (source, entity) order by h.id",
    ).fetch_all(db).await?)
}

pub async fn seen(db: &mut PgConnection) -> Result<Vec<Seen>> {
    Ok(sqlx::query_as("select source, entity, seen from energy_state").fetch_all(db).await?)
}

pub async fn down_payments(db: &mut PgConnection, tenancy: i32) -> Result<Vec<DownPayment>> {
    let rows: Vec<(NaiveDate, Decimal)> =
        sqlx::query_as("select month, amount from down_payment where tenancy_id = $1 order by month")
            .bind(tenancy).fetch_all(db).await?;
    Ok(rows.into_iter().map(|(from, amount)| DownPayment { from, amount }).collect())
}

/// Newest first.
pub async fn bills(db: &mut PgConnection) -> Result<Vec<BillRow>> {
    Ok(sqlx::query_as("select id, tenancy_id, figures, monthly, down_payment, created_at from bill order by id desc")
        .fetch_all(db).await?)
}
