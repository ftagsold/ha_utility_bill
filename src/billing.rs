//! Collects everything for a bill and creates it.

use crate::{
    App,
    calc::{self, BillInput, Correction, Energy, Figures, FixedCost, Party, Point, Segment, Water, WaterMeter},
    db,
    error::{Error, Result, conflict, internal, invalid},
    pdf::{self, Monthly, NewDownPayment},
    storage,
};
use chrono::{Datelike, Days, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

#[derive(Deserialize, Clone)]
pub struct Request {
    /// The period the landlord sees, so a second click cannot bill the next one.
    pub period: i32,
    pub down_payment: Decimal,
    pub from: NaiveDate,
    /// Also keep a landlord overview PDF.
    #[serde(default)]
    pub landlord_copy: bool,
}

/// Names of the sources that are billed, as the bill shows them.
pub const BILLED: [(&str, &str); 5] = [
    ("heating", "Heizung"), ("hot_water", "Warmwasser"), ("household", "Haushaltsstrom"),
    ("heating_pump", "Umwälzpumpe"), ("circulation_pump", "Zirkulationspumpe"),
];

/// Readings by hand as points in time: the start of the period, readings in between, the day after its end.
pub async fn points(db: &mut PgConnection, period: &db::Period, source: &str) -> Result<Vec<Point>> {
    let mut points = vec![];
    for r in db::energy_readings(db, period.id).await?.into_iter().filter(|r| r.source == source) {
        let day = match (r.kind.as_str(), r.day) {
            ("start", _) => period.start_on,
            ("end", _) => period.end_on + Days::new(1),
            // a shorter period leaves some behind
            (_, Some(day)) if day > period.start_on && day <= period.end_on => day,
            _ => continue,
        };
        points.push(Point { day, value: r.value });
    }
    points.sort_by_key(|p| p.day);
    Ok(points)
}

/// kWh and cost of every day, from Home Assistant or from readings by hand.
pub async fn days(db: &mut PgConnection, period: &db::Period, source: &str) -> Result<Vec<(NaiveDate, Decimal, Decimal)>> {
    if db::settings(db).await?.entities.is_manual(source) {
        let points = points(db, period, source).await?;
        // without a price nothing is known yet, the list of what is missing says so
        return Ok(calc::spread(&points, &db::prices(db).await?).unwrap_or_default());
    }
    Ok(sqlx::query_as("select day, kwh, cost from energy_day where source = $1 and day between $2 and $3 order by day")
        .bind(source).bind(period.start_on).bind(period.end_on)
        .fetch_all(db).await?)
}

pub async fn energy(db: &mut PgConnection, period: &db::Period, source: &str) -> Result<Energy> {
    let days = days(db, period, source).await?;
    let corrections = db::corrections(db, period.id).await?
        .into_iter()
        .filter(|c| c.target == source)
        .map(|c| Correction { target: c.target, kwh: c.kwh, cost: c.cost, note: c.note })
        .collect();
    Ok(Energy { kwh: days.iter().map(|d| d.1).sum(), cost: days.iter().map(|d| d.2).sum(), corrections })
}

/// Soft warnings for the landlord: a total meter that is below the sum of its sub-meters. The bill
/// still works (it trusts the total meter and scales), this only flags the odd data.
pub async fn warnings(db: &mut PgConnection, period: &db::Period) -> Result<Vec<String>> {
    let mut out = vec![];
    let entities = db::settings(db).await?.entities;
    if !entities.pump.is_empty() || entities.is_manual("pump") {
        let pump = energy(db, period, "pump").await?.total_cost();
        let mut combined = energy(db, period, "heating").await?.total_cost() + energy(db, period, "hot_water").await?.total_cost();
        for source in ["heating_pump", "circulation_pump"] {
            combined += optional(db, period, source).await?.map_or(Decimal::ZERO, |e| e.total_cost());
        }
        if pump > Decimal::ZERO && combined > pump {
            out.push("Wärmepumpe: Heizung, Warmwasser und Pumpen zusammen übersteigen den Gesamtzähler. Die Abrechnung nimmt den Gesamtzähler und verteilt anteilig.".to_string());
        }
    }
    let readings = db::readings(db, period.id).await?;
    let all = db::meters(db).await?;
    let used = |id: i32| -> Option<Decimal> {
        let own: Vec<_> = readings.iter().filter(|r| r.meter_id == id).collect();
        segments(&own).map(|s| s.iter().map(|x| x.end - x.start).sum())
    };
    for m in all.iter().filter(|m| m.main) {
        let subs: Decimal = all.iter().filter(|s| s.main_id == Some(m.id)).filter_map(|s| used(s.id)).sum();
        if let Some(reading) = used(m.id)
            && subs > Decimal::ZERO && reading < subs
        {
            let name = if m.name.is_empty() { "Hauptwasserzähler".to_string() } else { format!("Hauptwasserzähler {}", m.name) };
            out.push(format!("{name}: Die Summe der Einzelzähler übersteigt den Zähler. Die Abrechnung nimmt den Zähler und verteilt anteilig."));
        }
    }
    Ok(out)
}

pub async fn monthly(db: &mut PgConnection, period: &db::Period) -> Result<Monthly> {
    let mut result = Monthly::new();
    for (day, kwh, _) in days(db, period, "heating").await? {
        *result.entry(day.with_day(1).expect("every month has a first day")).or_default() += kwh;
    }
    Ok(result)
}

/// A meter that is optional altogether: counted once it has an entity or is read by hand.
pub async fn optional(db: &mut PgConnection, period: &db::Period, source: &str) -> Result<Option<Energy>> {
    let e = db::settings(db).await?.entities;
    let set = e.meters().any(|(s, _)| s == source) || e.is_manual(source);
    Ok(if set { Some(energy(db, period, source).await?) } else { None })
}

/// Household electricity is billed once its meter has ever reported, or is read by hand.
pub async fn household(db: &mut PgConnection, period: &db::Period) -> Result<Option<Energy>> {
    let manual = db::settings(db).await?.entities.is_manual("household");
    let used: bool = sqlx::query_scalar(
        "select exists(select 1 from energy_day where source = 'household' and day between $1 and $2)
             or exists(select 1 from correction where target = 'household' and period_id = $3)",
    ).bind(period.start_on).bind(period.end_on).bind(period.id).fetch_one(&mut *db).await?;
    Ok(if used || manual { Some(energy(db, period, "household").await?) } else { None })
}

fn german(day: NaiveDate) -> String {
    day.format("%d.%m.%Y").to_string()
}

/// Days of the period without an amount.
fn uncharged(list: &mut Vec<String>, name: &str, rates: &[calc::Rate], period: &db::Period) {
    match calc::uncharged(rates, period.start_on, period.end_on) {
        Some(_) if rates.is_empty() => list.push(format!("Betrag für {name}")),
        Some((from, to)) => list.push(format!("Betrag für {name} vom {} bis {}", german(from), german(to))),
        None => {}
    }
}

fn segments(readings: &[&db::Reading]) -> Option<Vec<Segment>> {
    let mut start = readings.iter().find(|r| r.kind == "start")?.value;
    let mut result = vec![];
    for r in readings {
        match r.kind.as_str() {
            "swap_out" => result.push(Segment { start, end: r.value }),
            "swap_in" => start = r.value,
            _ => {}
        }
    }
    result.push(Segment { start, end: readings.iter().find(|r| r.kind == "end")?.value });
    Some(result)
}

/// What still has to be entered before a bill is possible.
pub async fn missing(db: &mut PgConnection, period: &db::Period) -> Result<Vec<String>> {
    let mut list = vec![];
    let meters = db::meters(db).await?;
    let readings = db::readings(db, period.id).await?;
    for m in &meters {
        for (kind, name) in [("start", "Anfangsstand"), ("end", "Endstand")] {
            if !readings.iter().any(|r| r.meter_id == m.id && r.kind == kind) {
                let party = if m.party == "tenant" { "Mieter" } else { "Vermieter" };
                list.push(format!("{name} {}, {} ({party})", m.room, m.label));
            }
        }
    }
    if meters.is_empty() {
        list.push("Räume mit Wasserzählern".into());
    }
    let rates = db::rates(db).await?;
    uncharged(&mut list, "Wasser und Abwasser", &db::rates_of(&rates, None), period);
    for c in db::costs(db, period.id).await? {
        uncharged(&mut list, &c.name, &db::rates_of(&rates, Some(c.uid)), period);
    }
    for h in db::holds(db).await? {
        list.push(format!("Unklarer Zählerstand: {}", h.entity));
    }
    let settings = db::settings(db).await?;
    let e = &settings.entities;
    // meters in Home Assistant only count with the price from there; hand readings need some price
    let read_by_hand = BILLED.iter().any(|(s, _)| e.is_manual(s));
    if (e.uses_sensors() && e.price.is_empty()) || (e.price_off && read_by_hand) {
        list.push("Strompreis in den Einstellungen".into());
    }
    let mut measured = true;
    for source in ["heating", "hot_water"] {
        if e.is_manual(source) {
            continue;
        }
        let data: bool = sqlx::query_scalar(
            "select exists(select 1 from energy_day where source = $1 and day between $2 and $3)
                 or exists(select 1 from correction where target = $1 and period_id = $4)",
        ).bind(source).bind(period.start_on).bind(period.end_on).bind(period.id).fetch_one(&mut *db).await?;
        measured &= data;
    }
    if !measured && !e.heating.is_empty() && !e.hot_water.is_empty() {
        list.push("Stromdaten für Heizung und Warmwasser".into());
    }
    let readings = db::energy_readings(db, period.id).await?;
    let mut manual = false;
    for (source, name) in BILLED.into_iter().filter(|(s, _)| e.is_manual(s)) {
        manual = true;
        for (kind, what) in [("start", "Anfangsstand"), ("end", "Endstand")] {
            if !readings.iter().any(|r| r.source == source && r.kind == kind) {
                list.push(format!("{what} Stromzähler {name}"));
            }
        }
    }
    if manual && !e.price_off && calc::price_at(&db::prices(db).await?, period.start_on).is_none() {
        list.push(format!("Strompreis für abgelesene Stromzähler ab {}", german(period.start_on)));
    }
    if settings.landlord.name.is_empty() || settings.landlord.lines.is_empty() || settings.landlord.iban.is_empty() {
        list.push("Absender und Bankverbindung".into());
    }
    Ok(list)
}

pub async fn figures(db: &mut PgConnection, period: &db::Period, tenancy: &db::Tenancy) -> Result<Figures> {
    let list = missing(db, period).await?;
    if !list.is_empty() {
        return Err(conflict(format!("Es fehlt noch: {}.", list.join(", "))));
    }
    let readings = db::readings(db, period.id).await?;
    let all = db::meters(db).await?;
    let usage = |id: i32| -> Result<Decimal> {
        let own: Vec<_> = readings.iter().filter(|r| r.meter_id == id).collect();
        Ok(segments(&own).ok_or_else(|| conflict("Es fehlen Zählerstände."))?.iter().map(|s| s.end - s.start).sum())
    };
    let mut meters = vec![];
    for m in all.iter().filter(|m| !m.main) {
        let own: Vec<_> = readings.iter().filter(|r| r.meter_id == m.id).collect();
        meters.push(WaterMeter {
            party: if m.party == "tenant" { Party::Tenant } else { Party::Landlord },
            water: if m.water == "cold" { Water::Cold } else { Water::Warm },
            segments: segments(&own).ok_or_else(|| conflict("Es fehlen Zählerstände."))?,
            room: if m.suffix.is_empty() { m.room.clone() } else { format!("{}, {}", m.room, m.suffix) },
        });
    }
    // one entry per main meter: its reading and the sub-meters assigned to it, with its own split
    let mut main_water = vec![];
    for m in all.iter().filter(|m| m.main) {
        let (mut tenant_subs, mut total_subs) = (Decimal::ZERO, Decimal::ZERO);
        for s in all.iter().filter(|s| s.main_id == Some(m.id)) {
            let u = usage(s.id)?;
            total_subs += u;
            if s.party == "tenant" {
                tenant_subs += u;
            }
        }
        let split = m.main_split.as_ref().map(|j| j.0).unwrap_or_default();
        let name = if m.name.is_empty() { "Hauptwasserzähler".to_string() } else { format!("Hauptwasserzähler {}", m.name) };
        main_water.push(calc::MainWater { name, reading: usage(m.id)?, tenant_subs, total_subs, split });
    }
    let settings = db::settings(db).await?;
    let pump = optional(db, period, "pump").await?;
    let rates = db::rates(db).await?;
    let charged = |cost| calc::charged(&db::rates_of(&rates, cost), period.start_on, period.end_on);
    let fixed = db::costs(db, period.id).await?
        .into_iter()
        .map(|c| FixedCost {
            amount: charged(Some(c.uid)),
            id: c.uid.to_string(),
            name: c.name,
            key: c.key,
            tenant_units: c.tenant_units,
            total_units: c.total_units,
        })
        .collect();
    Ok(calc::calculate(BillInput {
        start: period.start_on,
        end: period.end_on,
        heating: energy(db, period, "heating").await?,
        hot_water: energy(db, period, "hot_water").await?,
        household: household(db, period).await?,
        meters,
        water_invoice: charged(None),
        fixed,
        corrections: db::corrections(db, period.id).await?
            .into_iter()
            .filter(|c| c.target == "water" || c.target.starts_with("fixed:"))
            .map(|c| Correction { target: c.target, kwh: c.kwh, cost: c.cost, note: c.note })
            .collect(),
        pump,
        pump_split: settings.pump_split,
        heating_pump: optional(db, period, "heating_pump").await?,
        circulation_pump: optional(db, period, "circulation_pump").await?,
        main_water,
        down_payments: db::down_payments(db, tenancy.id).await?,
        paid_override: period.paid_override,
    })?)
}

pub struct Prepared {
    pub pdf: Vec<u8>,
    figures: Figures,
    monthly: Monthly,
    down_payment: NewDownPayment,
    tenancy: db::Tenancy,
}

pub async fn prepare(app: &App, db: &mut PgConnection, period: &db::Period, request: &Request, draft: bool) -> Result<Prepared> {
    if period.id != request.period {
        return Err(conflict("Dieser Zeitraum ist schon abgerechnet. Bitte neu laden."));
    }
    let today = app.today();
    if !draft && today <= period.end_on {
        return Err(conflict("Der Zeitraum ist noch nicht zu Ende."));
    }
    if request.from.day() != 1 || request.from <= today {
        return Err(invalid("Die neue Vorauszahlung muss in einem kommenden Monat beginnen."));
    }
    if request.down_payment < Decimal::ZERO || request.down_payment.normalize().scale() > 2 {
        return Err(invalid("Ungültige Vorauszahlung."));
    }
    let tenancy = db::tenancy(db).await?.ok_or_else(|| conflict("Es ist kein Mieter eingetragen."))?;
    let figures = figures(db, period, &tenancy).await?;
    let monthly = monthly(db, period).await?;
    let previous = db::bills(db).await?
        .into_iter()
        .next()
        .filter(|b| b.tenancy_id == tenancy.id)
        .map(|b| (b.figures.0, b.monthly.0));
    let down_payment = NewDownPayment {
        // in force right before the new amount starts
        old: calc::down_payment_at(&figures.input.down_payments, request.from - Months::new(1)),
        new: request.down_payment,
        from: request.from,
    };
    let settings = db::settings(db).await?;

    let (figures, monthly, down_payment, tenancy, pdf) = tokio::task::spawn_blocking(move || {
        let recipient = pdf::Tenant { name: tenancy.name.clone(), lines: tenancy.lines.clone() };
        let pdf = pdf::render(&pdf::Bill {
            draft,
            date: today,
            landlord: &settings.landlord,
            tenant: &recipient,
            salutation: &tenancy.salutation,
            figures: &figures,
            monthly: &monthly,
            previous: previous.as_ref(),
            down_payment: &down_payment,
        });
        (figures, monthly, down_payment, tenancy, pdf)
    })
    .await
    .map_err(internal)?;
    Ok(Prepared { pdf: pdf.map_err(internal)?, figures, monthly, down_payment, tenancy })
}

/// The landlord overview of one bill. `before` is the bill's id once it is stored, so later bills stay out.
pub async fn landlord_report(
    db: &mut PgConnection, figures: Figures, monthly: Monthly, tenancy: i32, before: Option<i32>, own_kwh: Option<Decimal>, today: NaiveDate,
) -> Result<Vec<u8>> {
    let mut earlier: Vec<_> = db::bills(db).await?.into_iter().filter(|b| before.is_none_or(|id| b.id < id)).collect();
    let previous = earlier.iter().find(|b| b.tenancy_id == tenancy).map(|b| (b.figures.0.clone(), b.monthly.0.clone()));
    // newest first from the database, the chart wants the last nine oldest first
    earlier.truncate(9);
    let history: Vec<Figures> = earlier.into_iter().rev().map(|b| b.figures.0).collect();
    let landlord = db::settings(db).await?.landlord;
    tokio::task::spawn_blocking(move || {
        pdf::landlord_report(&pdf::Report {
            figures: &figures, monthly: &monthly, previous: previous.as_ref(), history: &history, own_kwh, landlord: &landlord, date: today,
        })
    })
    .await.map_err(internal)?.map_err(internal)
}

/// Date prefix shared by every stored file: compact start and end of the period.
pub fn folder(period: &db::Period) -> String {
    format!("{}_{}", period.start_on.format("%Y%m%d"), period.end_on.format("%Y%m%d"))
}

pub async fn create(app: &App, request: Request, user: &str) -> Result<i32> {
    let mut tx = app.pool.begin().await?;
    let period = db::lock_period(&mut tx).await?;
    let p = prepare(app, &mut tx, &period, &request, false).await?;

    let file = Uuid::new_v4();
    let path = format!("{0}/{0}_Abrechnung_{1}.pdf", folder(&period), &file.to_string()[..8]);
    let hash = storage::sha256(&p.pdf);
    app.storage.put(&path, "application/pdf", p.pdf).await?;

    sqlx::query("insert into file (id, path, sha256, mime, party, tenancy_id) values ($1, $2, $3, 'application/pdf', 'tenant', $4)")
        .bind(file).bind(&path).bind(hash).bind(p.tenancy.id)
        .execute(&mut *tx).await?;
    // the landlord copy looks at the bills before this one
    let own_kwh = optional(&mut tx, &period, "landlord").await?.map(|e| e.total_kwh());
    let report = if request.landlord_copy {
        Some(landlord_report(&mut tx, p.figures.clone(), p.monthly.clone(), p.tenancy.id, None, own_kwh, app.today()).await?)
    } else {
        None
    };
    let bill: i32 = sqlx::query_scalar(
        "insert into bill (period_id, tenancy_id, figures, monthly, down_payment, file_id, created_by)
         values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(period.id).bind(p.tenancy.id).bind(Json(&p.figures)).bind(Json(&p.monthly)).bind(Json(&p.down_payment)).bind(file).bind(user)
    .fetch_one(&mut *tx).await?;

    if let Some(report) = report {
        let id = Uuid::new_v4();
        let path = format!("{0}/{0}_Vermieter_{1}.pdf", folder(&period), &id.to_string()[..8]);
        let hash = storage::sha256(&report);
        app.storage.put(&path, "application/pdf", report).await?;
        sqlx::query("insert into file (id, path, sha256, mime, party, tenancy_id) values ($1, $2, $3, 'application/pdf', 'landlord', null)")
            .bind(id).bind(&path).bind(hash).execute(&mut *tx).await?;
        sqlx::query("update bill set landlord_file_id = $1 where id = $2").bind(id).bind(bill).execute(&mut *tx).await?;
    }
    sqlx::query(
        "insert into down_payment values ($1, $2, $3) on conflict (tenancy_id, month) do update set amount = excluded.amount",
    )
    .bind(p.tenancy.id).bind(p.down_payment.from).bind(p.down_payment.new)
    .execute(&mut *tx).await?;

    sqlx::query("update period set closed = true where id = $1").bind(period.id).execute(&mut *tx).await?;
    let start = period.end_on + Days::new(1);
    let next: i32 = sqlx::query_scalar("insert into period (start_on, end_on) values ($1, $2) returning id")
        .bind(start).bind(year_end(start))
        .fetch_one(&mut *tx).await?;
    sqlx::query("update meter set hidden = true where retired").execute(&mut *tx).await?;
    sqlx::query(
        "update room set hidden = true where retired and not exists(select 1 from meter where room_id = room.id and not meter.hidden)",
    ).execute(&mut *tx).await?;
    // only confirmed values, the photo stays with them
    sqlx::query(
        "insert into reading (meter_id, period_id, kind, value, file_id, carried, entered_by, entered_at)
         select r.meter_id, $2, 'start', r.value, r.file_id, true, r.entered_by, r.entered_at
         from reading r join meter m on m.id = r.meter_id
         where r.period_id = $1 and r.kind = 'end' and not r.replaced and not m.hidden",
    ).bind(period.id).bind(next).execute(&mut *tx).await?;
    sqlx::query(
        "insert into energy_reading (period_id, source, kind, value, carried, entered_by, entered_at)
         select $2, source, 'start', value, true, entered_by, entered_at from energy_reading where period_id = $1 and kind = 'end'",
    ).bind(period.id).bind(next).execute(&mut *tx).await?;
    sqlx::query(
        "insert into cost_item (uid, period_id, name, key, tenant_units, total_units)
         select uid, $2, name, key, tenant_units, total_units from cost_item where period_id = $1 order by id",
    ).bind(period.id).bind(next).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(bill)
}

pub fn year_end(start: NaiveDate) -> NaiveDate {
    start + Months::new(12) - Days::new(1)
}

pub fn check_period(start: NaiveDate, end: NaiveDate) -> Result<()> {
    if calc::valid_period(start, end) { Ok(()) } else { Err(Error::from(calc::CalcError::Period)) }
}
