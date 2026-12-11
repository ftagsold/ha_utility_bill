//! Everything a panel shows, filtered by role.

use super::{Context, Role, readings::OPEN_DAYS};
use crate::{billing, calc::{self, Party}, compare::compare, db, error::Result, estimate::{Fixed, Running, estimate}, pdf};
use axum::{Json, extract::State};
use chrono::{Datelike, Days};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgConnection;

/// Tenant's share of the water bill for the preview: half until the first bill shows the real
/// split, then the measured share of last year. The bill itself stays strictly by consumption.
fn water_preview_share(previous: Option<&calc::Figures>) -> Decimal {
    match previous {
        Some(f) if f.house_water.sum() > Decimal::ZERO => f.tenant_water.sum() / f.house_water.sum(),
        _ => Decimal::new(5, 1),
    }
}

async fn bills(c: &Context, db: &mut PgConnection, tenancy: Option<i32>) -> Result<Vec<Value>> {
    let rows: Vec<_> = db::bills(db).await?
        .into_iter()
        .filter(|b| c.role == Role::Landlord || Some(b.tenancy_id) == tenancy)
        .collect();
    Ok(rows
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let comparison = rows.get(i + 1)
                .filter(|p| p.tenancy_id == b.tenancy_id)
                .map(|p| compare(&p.figures, &b.figures));
            let mut figures = b.figures.0.clone();
            if c.role == Role::Tenant {
                figures.input.meters.retain(|m| m.party == Party::Tenant);
            }
            json!({
                "id": b.id,
                "label": pdf::label(figures.input.start, figures.input.end),
                "created_at": b.created_at,
                "figures": figures,
                "monthly": b.monthly.0,
                "down_payment": b.down_payment.0,
                "comparison": comparison,
                "landlord_file": c.role == Role::Landlord && b.landlord_file_id.is_some(),
            })
        })
        .collect())
}

pub async fn get(State(c): State<Context>) -> Result<Json<Value>> {
    let landlord = c.role == Role::Landlord;
    let today = c.app.today();
    // one consistent view
    let mut tx = c.app.pool.begin_with("begin isolation level repeatable read read only").await?;
    let db = &mut *tx;

    let tenancy = db::tenancy(db).await?;
    let tenancy_id = tenancy.as_ref().map(|t| t.id);
    let mut state = json!({
        "role": if landlord { "landlord" } else { "tenant" },
        "today": today,
        "tenancy": tenancy,
        "bills": bills(&c, db, tenancy_id).await?,
        "period": null,
    });
    if landlord {
        state["settings"] = json!(db::settings(db).await?);
        state["seen"] = json!(db::seen(db).await?);
        // filled below once there is a period; the settings page reads it either way
        state["meters"] = json!([]);
    }
    let (Some(period), Some(tenancy)) = (db::period(db).await?, tenancy) else {
        return Ok(Json(state));
    };

    let payments = db::down_payments(db, tenancy.id).await?;
    let month = today.with_day(1).expect("every month has a first day");
    state["down_payment"] = json!({
        "current": calc::down_payment_at(&payments, month),
        "next": payments.iter().find(|p| p.from > month),
        "all": landlord.then_some(&payments),
    });

    let until = today.min(period.end_on);
    let heating = billing::energy(db, &period, "heating").await?;
    let hot_water = billing::energy(db, &period, "hot_water").await?;
    let household = billing::household(db, &period).await?;
    let heating_pump = billing::optional(db, &period, "heating_pump").await?;
    let circulation_pump = billing::optional(db, &period, "circulation_pump").await?;
    let cost_of = |e: &Option<calc::Energy>| e.as_ref().map_or(Decimal::ZERO, |e| e.total_cost());
    // the circulators count like the line they belong to
    let heat_cost = heating.total_cost() + cost_of(&heating_pump);
    let hw_cost = hot_water.total_cost() + cost_of(&circulation_pump);
    // the last bill of these tenants, the real split is known only after the readings
    let previous_bill = db::bills(db).await?
        .into_iter()
        .next()
        .filter(|b| landlord || b.tenancy_id == tenancy.id)
        .map(|b| b.figures.0);
    let share = previous_bill.as_ref().map(|f| f.tenant_water.warm / f.house_water.warm);
    let so_far = heat_cost
        + household.as_ref().map_or(Decimal::ZERO, |e| e.total_cost())
        + share.map_or(Decimal::ZERO, |s| s * hw_cost);
    state["energy"] = json!({
        "heating": { "kwh": heating.total_kwh(), "cost": calc::cents(heating.total_cost()) },
        "hot_water": { "kwh": hot_water.total_kwh(), "cost": calc::cents(hot_water.total_cost()), "share": share },
        "household": household.as_ref().map(|e| json!({ "kwh": e.total_kwh(), "cost": calc::cents(e.total_cost()) })),
        "heating_pump": heating_pump.as_ref().map(|e| json!({ "kwh": e.total_kwh(), "cost": calc::cents(e.total_cost()) })),
        "circulation_pump": circulation_pump.as_ref().map(|e| json!({ "kwh": e.total_kwh(), "cost": calc::cents(e.total_cost()) })),
        "monthly": billing::monthly(db, &period).await?,
        "cost_so_far": calc::cents(so_far),
        "paid_so_far": calc::down_payments_due(&payments, period.start_on, until),
    });

    let mut meters = db::meters(db).await?;
    let mut readings = db::readings(db, period.id).await?;
    if !landlord {
        meters.retain(|m| m.party == "tenant");
        readings.retain(|r| meters.iter().any(|m| m.id == r.meter_id));
        // photos of earlier tenants stay private
        let visible: Vec<uuid::Uuid> = sqlx::query_scalar("select id from file where tenancy_id = $1")
            .bind(tenancy.id).fetch_all(&mut *db).await?;
        for r in &mut readings {
            if r.file_id.is_some_and(|id| !visible.contains(&id)) {
                r.file_id = None;
                r.entered_by.clear();
            }
        }
    }
    state["meters"] = meters
        .iter()
        .map(|m| {
            let mut value = json!(m);
            value["readings"] = json!(readings.iter().filter(|r| r.meter_id == m.id).collect::<Vec<_>>());
            value
        })
        .collect();

    let opens = period.end_on - Days::new(OPEN_DAYS);
    state["period"] = json!({
        "id": period.id,
        "start_on": period.start_on,
        "end_on": period.end_on,
        "label": pdf::label(period.start_on, period.end_on),
        "opens_on": opens,
        "open": today >= opens,
        "ended": today > period.end_on,
    });
    // what each fixed cost is now, and what the tenants pay for it in an average month
    let rates = db::rates(db).await?;
    let mut fixed = vec![];
    for c in db::costs(db, period.id).await? {
        let Some(now) = db::rates_of(&rates, Some(c.uid)).into_iter().filter(|r| r.from <= today).max_by_key(|r| r.from) else { continue };
        let monthly = now.amount / Decimal::from(now.every) * c.tenant_units / c.total_units;
        fixed.push(json!({ "name": c.name, "key": c.key, "tenant_units": c.tenant_units, "total_units": c.total_units, "rate": now, "monthly": calc::cents(monthly) }));
    }
    // water is split by consumption, not by units; the preview shows the tenant's share
    if let Some(now) = db::rates_of(&rates, None).into_iter().filter(|r| r.from <= today).max_by_key(|r| r.from) {
        let share = water_preview_share(previous_bill.as_ref());
        let monthly = now.amount / Decimal::from(now.every) * share;
        fixed.push(json!({
            "name": "Wasser", "water": true, "share": share,
            "estimated": previous_bill.is_none(), "rate": now, "monthly": calc::cents(monthly),
        }));
    }
    state["fixed"] = json!(fixed);

    if landlord {
        state["period"]["paid_override"] = json!(period.paid_override);
        let rates = db::rates(db).await?;
        // what each cost has: its amounts, their sum in the period and the days still without one
        let billed = |cost: Option<uuid::Uuid>| {
            let own = db::rates_of(&rates, cost);
            json!({
                "rates": rates.iter().filter(|r| r.cost_uid == cost).collect::<Vec<_>>(),
                "amount": (!own.is_empty()).then(|| calc::cents(calc::charged(&own, period.start_on, period.end_on))),
                "gaps": calc::uncharged(&own, period.start_on, period.end_on).filter(|_| !own.is_empty()).into_iter().collect::<Vec<_>>(),
            })
        };
        state["water"] = billed(None);
        // a cost that has a correction or appears in a bill can no longer be deleted
        let corr_targets: Vec<String> = sqlx::query_scalar("select target from correction where period_id = $1").bind(period.id).fetch_all(&mut *db).await?;
        let billed_ids: Vec<String> = sqlx::query_scalar("select l->>'id' from bill, jsonb_array_elements(figures -> 'lines') l").fetch_all(&mut *db).await?;
        state["costs"] = db::costs(db, period.id).await?
            .iter()
            .map(|c| {
                let mut value = json!(c);
                value.as_object_mut().expect("a cost is an object").extend(billed(Some(c.uid)).as_object().expect("an object").clone());
                let target = format!("fixed:{}", c.uid);
                value["deletable"] = json!(!corr_targets.contains(&target) && !billed_ids.contains(&target));
                value
            })
            .collect();
        state["energy_readings"] = json!(db::energy_readings(db, period.id).await?);
        state["prices"] = json!(db::prices(db).await?);
        let rooms: Vec<(i32, String, String, i32, bool)> =
            sqlx::query_as("select id, name, party, position, retired from room where not hidden order by party desc, position, id").fetch_all(&mut *db).await?;
        state["rooms"] = rooms.iter().map(|(id, name, party, position, retired)| json!({ "id": id, "name": name, "party": party, "position": position, "retired": retired })).collect();
        state["corrections"] = json!(db::corrections(db, period.id).await?);
        state["holds"] = json!(db::holds(db).await?);
        let own = billing::energy(db, &period, "landlord").await?;
        state["energy"]["landlord"] = json!({ "kwh": own.kwh });
        let missing = billing::missing(db, &period).await?;
        state["preview"] = Value::Null;
        if missing.is_empty() {
            state["preview"] = match billing::figures(db, &period, &tenancy).await {
                Ok(f) => json!({
                    "suggestion": calc::suggested_down_payment(f.total, f.input.start, f.input.end),
                    "figures": f,
                }),
                Err(e) => json!({ "error": e.1 }),
            };
        }
        state["missing"] = json!(missing);
        state["warnings"] = json!(billing::warnings(db, &period).await?);
    }

    // exact once everything is in, a forecast before that
    let complete = if today > period.end_on { billing::figures(db, &period, &tenancy).await.ok() } else { None };
    let previous = db::bills(db).await?.into_iter().next().filter(|b| b.tenancy_id == tenancy.id).map(|b| b.figures.0);
    let costs = db::costs(db, period.id).await?;
    let rates = db::rates(db).await?;
    // amounts hold until a new one comes, so the whole period is known
    let expected = |cost| {
        let own = db::rates_of(&rates, cost);
        (!own.is_empty()).then(|| calc::charged(&own, period.start_on, period.end_on))
    };
    let ids: Vec<String> = costs.iter().map(|c| format!("fixed:{}", c.uid)).collect();
    let fixed: Vec<Fixed> = costs
        .iter()
        .zip(&ids)
        .map(|(c, id)| Fixed { id, share: expected(Some(c.uid)).map(|a| a * c.tenant_units / c.total_units) })
        .collect();
    state["estimate"] = json!(estimate(&Running {
        start: period.start_on,
        end: period.end_on,
        today,
        current: calc::down_payment_at(&payments, month),
        heating: heat_cost,
        hot_water: hw_cost,
        household: household.as_ref().map(|e| e.total_cost()),
        water_invoice: expected(None),
        fixed: &fixed,
        previous: previous.as_ref(),
        complete: complete.as_ref(),
    }));
    Ok(Json(state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::{calculate, tests::sample};

    #[test]
    fn water_share_is_half_without_a_previous_bill() {
        assert_eq!(water_preview_share(None), Decimal::new(5, 1));
    }

    #[test]
    fn water_share_follows_last_year() {
        let last = calculate(sample()).unwrap();
        let expected = last.tenant_water.sum() / last.house_water.sum();
        assert!(expected > Decimal::ZERO);
        assert_eq!(water_preview_share(Some(&last)), expected);
    }
}
