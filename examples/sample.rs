//! Writes sample bills with invented data to samples/.

use chrono::{Months, NaiveDate};
use ha_utility_bill::{calc::*, pdf::*};
use rust_decimal::Decimal;
use std::{error::Error, fs};

fn n(x: f64) -> Decimal {
    Decimal::from_f64_retain(x).unwrap().round_dp(3)
}

fn year(i: u32, household: bool) -> (Figures, Monthly) {
    let start = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap() + Months::new(12 * i);
    let end = start + Months::new(12) - chrono::Days::new(1);
    let k = [1.0, 0.9, 0.97][i as usize];
    let price = [0.31, 0.32, 0.335][i as usize];
    let profile = [640., 540., 420., 230., 70., 0., 0., 0., 40., 220., 420., 600.];
    let monthly: Monthly =
        profile.iter().enumerate().map(|(m, v)| (start + Months::new(m as u32), n(v * k))).collect();
    let kwh: Decimal = monthly.values().sum();
    let energy = |kwh: Decimal| Energy { kwh, cost: kwh * n(price), corrections: vec![] };
    let rooms = [("Badezimmer", true, 31.2, 18.4), ("Küche", true, 12.8, 6.1), ("Gäste-WC", true, 5.3, 1.2),
                 ("Bad OG", false, 38.0, 22.9), ("Küche EG", false, 17.5, 9.0), ("Garten", false, 14.0, 0.0)];
    let mut meters = vec![];
    for (room, tenant, cold, warm) in rooms {
        for (water, use_) in [(Water::Cold, cold), (Water::Warm, warm)] {
            if use_ > 0.0 {
                let begin = use_ * i as f64 + 3.217;
                meters.push(WaterMeter {
                    room: room.into(),
                    party: if tenant { Party::Tenant } else { Party::Landlord },
                    water,
                    segments: vec![Segment { start: n(begin), end: n(begin + use_ * k) }],
                });
            }
        }
    }
    let fixed = |id: &str, name: &str, amount: f64, key: &str, t: i64, all: i64| FixedCost {
        id: id.into(), name: name.into(), amount: n(amount * (1.0 + 0.03 * i as f64)), key: key.into(),
        tenant_units: t.into(), total_units: all.into(),
    };
    let figures = calculate(BillInput {
        start, end,
        heating: energy(kwh),
        hot_water: energy(n(1150.0 * k)),
        household: household.then(|| energy(n(2310.0 * k))),
        meters,
        water_invoice: n(712.4 + 21.0 * i as f64),
        fixed: vec![
            fixed("1", "Grundsteuer", 486.2, "Wohnfläche m²", 78, 212),
            fixed("2", "Gebäudeversicherung", 734.9, "Wohnfläche m²", 78, 212),
            fixed("3", "Müllabfuhr", 268.0, "Personen", 2, 5),
        ],
        corrections: vec![],
        pump: None,
        pump_split: Default::default(),
        heating_pump: None,
        circulation_pump: None,
        main_water: vec![],
        down_payments: vec![DownPayment { from: start, amount: n([200.0, 165.0, 225.0][i as usize]) }],
        paid_override: None,
    }).unwrap();
    (figures, monthly)
}

fn main() -> Result<(), Box<dyn Error>> {
    fs::create_dir_all("samples")?;
    let landlord = Landlord { name: "Erika Beispiel".into(), lines: vec!["Musterweg 1".into(), "12345 Musterstadt".into()], iban: "DE00 0000 0000 0000 0000 00".into() };
    let tenant = Tenant { name: "Kim und Alex Muster".into(), lines: vec!["Musterweg 1a".into(), "12345 Musterstadt".into()] };
    let all = [year(0, false), year(1, false), year(2, true)];
    for (i, name) in ["1-erste", "2-mit-vorjahr", "3-mit-verlauf"].iter().enumerate() {
        let (figures, monthly) = &all[i];
        let old = figures.input.down_payments[0].amount;
        let new = suggested_down_payment(figures.total, figures.input.start, figures.input.end);
        let date = figures.input.end + chrono::Days::new(45);
        let pdf = render(&Bill {
            draft: i == 2, date, landlord: &landlord, tenant: &tenant, salutation: "Guten Tag Kim und Alex Muster,",
            figures, monthly, previous: i.checked_sub(1).map(|p| &all[p]),
            down_payment: &NewDownPayment { old, new, from: NaiveDate::from_ymd_opt(2028 + i as i32, 3, 1).unwrap() },
        })?;
        fs::write(format!("samples/{name}.pdf"), pdf)?;
    }
    Ok(())
}
