//! Electricity meters, pushed by Home Assistant every minute.

use crate::{App, calc, db::{self, Entities}, error::{Result, invalid, not_found}};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::{PgConnection, types::Json};

/// Larger jumps need a confirmation.
const JUMP: i64 = 500;

#[derive(Deserialize)]
pub struct Sample {
    pub source: String,
    pub entity: String,
    pub value: Decimal,
    /// As Home Assistant shows it.
    #[serde(default)]
    pub unit: String,
}

#[derive(Deserialize)]
pub struct Push {
    pub price: Decimal,
    #[serde(default)]
    pub price_unit: String,
    pub values: Vec<Sample>,
}

/// How many kWh one unit is. Without a unit kWh is assumed.
fn per_unit(unit: &str) -> Option<Decimal> {
    match unit.trim() {
        "" | "kWh" => Some(Decimal::ONE),
        "Wh" => Some(Decimal::new(1, 3)),
        "MWh" => Some(Decimal::ONE_THOUSAND),
        _ => None,
    }
}

/// Price per kWh in whole currency: "ct/kWh", "EUR/MWh", "€/kWh" or no unit.
fn price_per_kwh(price: Decimal, unit: &str) -> Option<Decimal> {
    let (money, energy) = unit.trim().split_once('/').unwrap_or((unit.trim(), "kWh"));
    let cents = ["ct", "cent", "cents", "c", "¢"].contains(&money.trim().to_lowercase().as_str());
    let price = if cents { price / Decimal::ONE_HUNDRED } else { price };
    Some(price / per_unit(energy)?)
}

/// Saves which entities to use. Meters that are no longer used are forgotten, so that choosing them again
/// later starts fresh instead of billing everything in between.
pub async fn configure(app: &App, mut entities: Entities) -> Result<()> {
    // an entity always wins over "no price"
    entities.price_off &= entities.price.is_empty();
    let mut all: Vec<&String> = entities.meters().map(|m| m.1).collect();
    let valid = |e: &str| e.len() <= 255 && e.split_once('.').is_some_and(|(d, n)| !d.is_empty() && !n.is_empty());
    if !all.iter().all(|e| valid(e)) || !(entities.price.is_empty() || valid(&entities.price)) {
        return Err(invalid("Ungültige Entität."));
    }
    let known = ["heating", "hot_water", "household", "landlord", "pump", "heating_pump", "circulation_pump"];
    if !entities.manual.iter().all(|s| known.contains(&s.as_str())) {
        return Err(invalid("Unbekannter Stromzähler."));
    }
    if entities.meters().any(|(source, _)| entities.is_manual(source)) {
        return Err(invalid("Ein Stromzähler kommt entweder aus Home Assistant oder wird von Hand abgelesen, nicht beides."));
    }
    let count = all.len();
    all.sort();
    all.dedup();
    if all.len() < count {
        return Err(invalid("Ein Zähler darf nur einmal vorkommen, sonst würde er doppelt abgerechnet."));
    }
    let mut tx = app.pool.begin().await?;
    sqlx::query(
        "insert into settings (data) values (jsonb_build_object('entities', $1::jsonb))
         on conflict (id) do update set data = settings.data || excluded.data",
    ).bind(Json(&entities)).execute(&mut *tx).await?;
    let used: Vec<String> = entities.meters().map(|(s, e)| format!("{s} {e}")).collect();
    for query in [
        "delete from energy_state where source || ' ' || entity <> all($1)",
        "delete from energy_hold where source || ' ' || entity <> all($1)",
    ] {
        sqlx::query(query).bind(&used).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn add(db: &mut PgConnection, source: &str, day: chrono::NaiveDate, kwh: Decimal, price: Decimal) -> Result<()> {
    sqlx::query(
        "insert into energy_day (source, day, kwh, cost) values ($1, $2, $3, $4)
         on conflict (source, day) do update set kwh = energy_day.kwh + excluded.kwh, cost = energy_day.cost + excluded.cost",
    )
    .bind(source).bind(day).bind(kwh).bind(kwh * price)
    .execute(db).await?;
    Ok(())
}

pub async fn push(app: &App, push: Push) -> Result<()> {
    let price = price_per_kwh(push.price, &push.price_unit)
        .filter(|p| *p >= Decimal::ZERO && *p <= Decimal::TEN)
        .ok_or_else(|| invalid("Unplausibler Strompreis."))?;
    let mut tx = app.pool.begin().await?;
    // waits for a change of the settings, so that a forgotten meter does not come back
    sqlx::query("select 1 from settings for share").execute(&mut *tx).await?;
    let entities = db::settings(&mut tx).await?.entities;
    for s in &push.values {
        let Some(factor) = per_unit(&s.unit) else {
            tracing::warn!("{}: unit {} is not supported", s.entity, s.unit);
            continue;
        };
        if s.value < Decimal::ZERO || !entities.meters().any(|(source, e)| source == s.source && *e == s.entity) {
            continue;
        }
        let value = s.value * factor;
        // the first value only sets the starting point
        sqlx::query("insert into energy_state values ($1, $2, $3, $4) on conflict (source, entity) do update set seen = excluded.seen")
            .bind(&s.source).bind(&s.entity).bind(value).bind((app.now)())
            .execute(&mut *tx).await?;
        let last: Decimal = sqlx::query_scalar("select raw from energy_state where source = $1 and entity = $2 for update")
            .bind(&s.source).bind(&s.entity)
            .fetch_one(&mut *tx).await?;
        let delta = value - last;
        if delta < Decimal::ZERO || delta >= JUMP.into() {
            sqlx::query(
                "insert into energy_hold (source, entity, raw, price, since) values ($1, $2, $3, $4, $5)
                 on conflict (source, entity) do update set raw = excluded.raw, price = excluded.price",
            )
            .bind(&s.source).bind(&s.entity).bind(value).bind(price).bind((app.now)())
            .execute(&mut *tx).await?;
            continue;
        }
        // plausible again, it was a glitch
        sqlx::query("delete from energy_hold where source = $1 and entity = $2")
            .bind(&s.source).bind(&s.entity)
            .execute(&mut *tx).await?;
        if delta > Decimal::ZERO {
            sqlx::query("update energy_state set raw = $3 where source = $1 and entity = $2")
                .bind(&s.source).bind(&s.entity).bind(value)
                .execute(&mut *tx).await?;
        }
        // also without consumption, so that summer months show up as zero
        add(&mut tx, &s.source, app.today(), delta, price).await?;
    }
    // one electricity price for everything: keep its history from the entity
    if entities.auto_price()
        && let Some(period) = db::period(&mut tx).await?
    {
        let prices = db::prices(&mut tx).await?;
        if let Some(from) = price_change(&prices, app.today(), period.start_on, price) {
            sqlx::query("insert into energy_price values ($1, $2) on conflict (from_on) do update set price = excluded.price")
                .bind(from).bind(price)
                .execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// When a pushed price belongs in the history, and from which day: the first one ever from the
/// period start so the whole period is covered, a later change from today, nothing if it already holds.
fn price_change(prices: &[calc::Price], today: chrono::NaiveDate, start: chrono::NaiveDate, price: Decimal) -> Option<chrono::NaiveDate> {
    if calc::price_at(prices, today) == Some(price) {
        return None;
    }
    Some(if prices.is_empty() { start } else { today.max(start) })
}

/// The landlord says how much was really used, the meter continues from its held value.
pub async fn resolve(app: &App, id: i32, kwh: Decimal) -> Result<()> {
    if kwh < Decimal::ZERO {
        return Err(invalid("Der Verbrauch darf nicht negativ sein."));
    }
    let mut tx = app.pool.begin().await?;
    let (source, entity, raw, price): (String, String, Decimal, Decimal) =
        sqlx::query_as("delete from energy_hold where id = $1 returning source, entity, raw, price")
            .bind(id)
            .fetch_optional(&mut *tx).await?
            .ok_or_else(not_found)?;
    sqlx::query("update energy_state set raw = $3 where source = $1 and entity = $2")
        .bind(&source).bind(&entity).bind(raw)
        .execute(&mut *tx).await?;
    add(&mut tx, &source, app.today(), kwh, price).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    #[test]
    fn units_of_price_and_energy() {
        for (price, unit, expected) in [
            (dec!(0.31), "EUR/kWh", Some(dec!(0.31))),
            (dec!(0.31), "", Some(dec!(0.31))),
            (dec!(0.31), "€", Some(dec!(0.31))),
            (dec!(31), "ct/kWh", Some(dec!(0.31))),
            (dec!(31), "Cent", Some(dec!(0.31))),
            (dec!(310), "€/MWh", Some(dec!(0.31))),
            (dec!(1), "€/m³", None),
        ] {
            assert_eq!(price_per_kwh(price, unit), expected, "{unit}");
        }
        assert_eq!(per_unit("Wh").map(|f| f * dec!(1500)), Some(dec!(1.5)));
        assert_eq!(per_unit("GJ"), None);
    }

    #[test]
    fn price_history_from_the_entity() {
        let day = |m, d| chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let start = day(1, 1);
        let today = day(6, 15);
        // nothing yet: the first price covers the period from its start
        assert_eq!(price_change(&[], today, start, dec!(0.33)), Some(start));
        let have = [calc::Price { from: start, price: dec!(0.33) }];
        // unchanged: no new entry
        assert_eq!(price_change(&have, today, start, dec!(0.33)), None);
        // changed: a new entry from today
        assert_eq!(price_change(&have, today, start, dec!(0.44)), Some(today));
    }
}
