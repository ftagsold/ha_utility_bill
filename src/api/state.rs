//! Everything a panel shows, filtered by role.

use super::{Context, Role, readings::OPEN_DAYS};
use crate::{billing, calc::{self, Party}, compare::compare, db, error::Result, estimate::{Fixed, Running, estimate}, pdf};
use axum::{Json, extract::State};
use chrono::{Datelike, Days};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgConnection;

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
    // share of the last bill, the real one is known only after the readings
    let share = db::bills(db).await?
        .into_iter()
        .next()
        .filter(|b| landlord || b.tenancy_id == tenancy.id)
        .map(|b| b.figures.0.tenant_water.warm / b.figures.0.house_water.warm);
    let so_far = heating.total_cost()
        + household.as_ref().map_or(Decimal::ZERO, |e| e.total_cost())
        + share.map_or(Decimal::ZERO, |s| s * hot_water.total_cost());
    state["energy"] = json!({
        "heating": { "kwh": heating.total_kwh(), "cost": calc::cents(heating.total_cost()) },
        "hot_water": { "kwh": hot_water.total_kwh(), "cost": calc::cents(hot_water.total_cost()), "share": share },
        "household": household.as_ref().map(|e| json!({ "kwh": e.total_kwh(), "cost": calc::cents(e.total_cost()) })),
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
    if landlord {
        state["period"]["water_invoice"] = json!(period.water_invoice);
        state["period"]["paid_override"] = json!(period.paid_override);
        let rooms: Vec<(i32, String, String, i32, bool)> =
            sqlx::query_as("select id, name, party, position, retired from room where not hidden order by party desc, position, id").fetch_all(&mut *db).await?;
        state["rooms"] = rooms.iter().map(|(id, name, party, position, retired)| json!({ "id": id, "name": name, "party": party, "position": position, "retired": retired })).collect();
        state["costs"] = json!(db::costs(db, period.id).await?);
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

        let complete: Option<calc::Figures> = serde_json::from_value(state["preview"]["figures"].clone()).ok();
        let previous = db::bills(db).await?.into_iter().next().filter(|b| b.tenancy_id == tenancy.id).map(|b| b.figures.0);
        let costs = db::costs(db, period.id).await?;
        let ids: Vec<String> = costs.iter().map(|c| format!("fixed:{}", c.uid)).collect();
        let fixed: Vec<Fixed> = costs
            .iter()
            .zip(&ids)
            .map(|(c, id)| Fixed { id, share: c.amount.map(|a| a * c.tenant_units / c.total_units) })
            .collect();
        state["estimate"] = json!(estimate(&Running {
            start: period.start_on,
            end: period.end_on,
            today,
            current: calc::down_payment_at(&payments, month),
            heating: heating.total_cost(),
            hot_water: hot_water.total_cost(),
            household: household.as_ref().map(|e| e.total_cost()),
            water_invoice: period.water_invoice,
            fixed: &fixed,
            previous: previous.as_ref(),
            complete: complete.as_ref(),
        }));
    }
    Ok(Json(state))
}
