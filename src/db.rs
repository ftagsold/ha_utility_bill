//! Rows and queries shared by several handlers.

use crate::{calc::{self, DownPayment, Figures, Price, Rate}, error::{Result, conflict}, pdf::{Landlord, Monthly, NewDownPayment}};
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
    /// How the heat-pump rest is shared with the tenant. (Main-water splits live per meter.)
    pub pump_split: calc::Split,
}

/// Where the numbers come from in Home Assistant, chosen in the panel. Several meters add up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entities {
    /// Price of electricity per kWh.
    pub price: String,
    /// No price at all. Without it and without an entity the price is entered by hand under costs.
    pub price_off: bool,
    pub heating: Vec<String>,
    pub hot_water: Vec<String>,
    /// Household electricity of the tenants, empty until they have a meter.
    pub household: Vec<String>,
    /// Electricity of the landlord, only shown.
    pub landlord: Vec<String>,
    /// Upstream total meter of the heat pump, optional.
    pub pump: Vec<String>,
    /// Heating circulator (Umwälzpumpe), counts with heating.
    pub heating_pump: Vec<String>,
    /// Hot water circulation pump (Zirkulationspumpe), counts with hot water.
    pub circulation_pump: Vec<String>,
    /// Sources without Home Assistant, their meters are read by hand.
    pub manual: Vec<String>,
}

impl Entities {
    /// Every meter with the source it counts for.
    pub fn meters(&self) -> impl Iterator<Item = (&'static str, &String)> {
        [("heating", &self.heating), ("hot_water", &self.hot_water), ("household", &self.household), ("landlord", &self.landlord), ("pump", &self.pump),
         ("heating_pump", &self.heating_pump), ("circulation_pump", &self.circulation_pump)]
            .into_iter()
            .flat_map(|(source, list)| list.iter().map(move |entity| (source, entity)))
    }

    pub fn is_manual(&self, source: &str) -> bool {
        self.manual.iter().any(|s| s == source)
    }

    /// Some source still counts with Home Assistant, so its price is needed.
    pub fn uses_sensors(&self) -> bool {
        self.meters().next().is_some()
    }

    /// The price comes from a Home Assistant entity, kept automatically — no matter whether the meter
    /// readings come from Home Assistant or are entered by hand. Then manual price entry is turned off.
    pub fn auto_price(&self) -> bool {
        !self.price.is_empty()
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
    pub paid_override: Option<Decimal>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Meter {
    pub id: i32,
    pub room_id: Option<i32>,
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
    /// A main meter for the whole house, not a unit's sub-meter.
    #[sqlx(default)]
    #[serde(default)]
    pub main: bool,
    /// Main meters only: optional HA entity to read the value from, and how the difference is shared.
    #[sqlx(default)]
    #[serde(default)]
    pub entity: Option<String>,
    #[sqlx(default)]
    #[serde(default)]
    pub main_split: Option<sqlx::types::Json<calc::Split>>,
    /// Sub-meters only: the main meter this one belongs to.
    #[sqlx(default)]
    #[serde(default)]
    pub main_id: Option<i32>,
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
    pub key: String,
    pub tenant_units: Decimal,
    pub total_units: Decimal,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct RateRow {
    pub id: i32,
    /// None for water and sewage.
    pub cost_uid: Option<Uuid>,
    pub from_on: NaiveDate,
    pub every: i32,
    pub amount: Decimal,
}

impl RateRow {
    pub fn rate(&self) -> Rate {
        Rate { from: self.from_on, every: self.every as u32, amount: self.amount }
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct EnergyReading {
    pub id: i32,
    pub source: String,
    pub kind: String,
    pub day: Option<NaiveDate>,
    pub value: Decimal,
    pub carried: bool,
    pub entered_by: String,
    pub entered_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CorrectionRow {
    pub id: i32,
    /// Bill line it adjusts: heating, hot_water, household, water, or fixed:<uuid>.
    pub target: String,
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
    #[sqlx(default)]
    pub landlord_file_id: Option<Uuid>,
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
        "select m.id, m.room_id, coalesce(r.name, '') room, coalesce(r.party, m.party, 'tenant') party, m.water, m.name, m.digits, m.decimals, m.retired, m.main, m.entity, m.main_split, m.main_id
         from meter m left join room r on r.id = m.room_id
         where not m.hidden order by coalesce(r.party, m.party) desc, r.position, r.id, m.water, m.id",
    ).fetch_all(db).await?;
    let groups: Vec<(Option<i32>, String)> = meters.iter().map(|m| (m.room_id, m.water.clone())).collect();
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
    Ok(sqlx::query_as("select id, uid, name, key, tenant_units, total_units from cost_item where period_id = $1 order by id")
        .bind(period).fetch_all(db).await?)
}

pub async fn rates(db: &mut PgConnection) -> Result<Vec<RateRow>> {
    Ok(sqlx::query_as("select id, cost_uid, from_on, every, amount from rate order by from_on").fetch_all(db).await?)
}

/// Those of one cost, or of the water with None.
pub fn rates_of(all: &[RateRow], cost: Option<Uuid>) -> Vec<Rate> {
    all.iter().filter(|r| r.cost_uid == cost).map(RateRow::rate).collect()
}

pub async fn energy_readings(db: &mut PgConnection, period: i32) -> Result<Vec<EnergyReading>> {
    Ok(sqlx::query_as(
        "select id, source, kind, day, value, carried, entered_by, entered_at
         from energy_reading where period_id = $1 order by source, kind <> 'start', kind = 'end', day",
    ).bind(period).fetch_all(db).await?)
}

pub async fn prices(db: &mut PgConnection) -> Result<Vec<Price>> {
    let rows: Vec<(NaiveDate, Decimal)> = sqlx::query_as("select from_on, price from energy_price order by from_on").fetch_all(db).await?;
    Ok(rows.into_iter().map(|(from, price)| Price { from, price }).collect())
}

pub async fn corrections(db: &mut PgConnection, period: i32) -> Result<Vec<CorrectionRow>> {
    Ok(sqlx::query_as("select id, target, kwh, cost, note from correction where period_id = $1 order by id")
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
    Ok(sqlx::query_as("select id, tenancy_id, figures, monthly, down_payment, created_at, landlord_file_id from bill order by id desc")
        .fetch_all(db).await?)
}
