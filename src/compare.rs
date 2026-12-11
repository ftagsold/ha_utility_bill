//! Comparison of a bill with the one before, for PDF and panels.

use crate::calc::{Figures, days};
use rust_decimal::Decimal;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Compared,
    New,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub id: String,
    pub name: String,
    pub unit: &'static str,
    pub previous: Option<Decimal>,
    pub current: Option<Decimal>,
    pub status: Status,
    /// Difference of the plain values.
    pub difference: Option<Decimal>,
    /// Per day if the periods differ in length. None if there is nothing to divide by.
    pub percent: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub previous_days: i64,
    pub current_days: i64,
    /// Percentages are per day. A leap day does not count as a difference.
    pub per_day: bool,
    pub costs: Vec<Change>,
    pub total: Change,
    pub paid: Change,
    /// Back payment or refund, a percentage would be meaningless.
    pub balance: Change,
    pub usage: Vec<Change>,
}

struct Scale {
    previous: Decimal,
    current: Decimal,
}

impl Scale {
    fn change(
        &self,
        id: &str,
        name: &str,
        unit: &'static str,
        previous: Option<Decimal>,
        current: Option<Decimal>,
    ) -> Change {
        let both = previous.zip(current);
        Change {
            id: id.into(),
            name: name.into(),
            unit,
            previous,
            current,
            status: match (previous, current) {
                (None, _) => Status::New,
                (_, None) => Status::Dropped,
                _ => Status::Compared,
            },
            difference: both.map(|(p, c)| c - p),
            percent: both.filter(|(p, _)| *p > Decimal::ZERO).map(|(p, c)| {
                let percent = (c * self.previous) / (p * self.current) - Decimal::ONE;
                (percent * Decimal::ONE_HUNDRED).round_dp(1)
            }),
        }
    }
}

/// Average price per kWh across all electricity of the bill.
fn price(f: &Figures) -> Option<Decimal> {
    let parts = [
        Some(&f.input.heating), Some(&f.input.hot_water), f.input.household.as_ref(),
        f.input.heating_pump.as_ref(), f.input.circulation_pump.as_ref(),
    ];
    let kwh: Decimal = parts.iter().flatten().map(|e| e.total_kwh()).sum();
    let cost: Decimal = parts.iter().flatten().map(|e| e.total_cost()).sum();
    (kwh > Decimal::ZERO).then(|| (cost / kwh).round_dp(4))
}

pub fn compare(previous: &Figures, current: &Figures) -> Comparison {
    let previous_days = days(previous.input.start, previous.input.end);
    let current_days = days(current.input.start, current.input.end);
    let per_day = (previous_days - current_days).abs() > 1;
    let scale = if per_day {
        Scale { previous: previous_days.into(), current: current_days.into() }
    } else {
        Scale { previous: Decimal::ONE, current: Decimal::ONE }
    };
    let plain = Scale { previous: Decimal::ONE, current: Decimal::ONE };

    let find = |f: &Figures, id: &str| f.lines.iter().find(|l| l.id == id).map(|l| l.share);
    let mut costs: Vec<Change> = current
        .lines
        .iter()
        .map(|l| scale.change(&l.id, &l.name, "€", find(previous, &l.id), Some(l.share)))
        .collect();
    costs.extend(
        previous
            .lines
            .iter()
            .filter(|l| find(current, &l.id).is_none())
            .map(|l| scale.change(&l.id, &l.name, "€", Some(l.share), None)),
    );

    let usage = |id, name, unit, value: fn(&Figures) -> Option<Decimal>| {
        let (p, c) = (value(previous), value(current));
        (p.is_some() || c.is_some()).then(|| scale.change(id, name, unit, p, c))
    };
    let mut rows = vec![
        usage("heating", "Heizung", "kWh", |f| Some(f.input.heating.total_kwh())),
        usage("hot_water", "Warmwasser (ganzes Haus)", "kWh", |f| Some(f.input.hot_water.total_kwh())),
        usage("household", "Haushaltsstrom", "kWh", |f| f.input.household.as_ref().map(|e| e.total_kwh())),
        usage("heating_pump", "Umwälzpumpe", "kWh", |f| f.input.heating_pump.as_ref().map(|e| e.total_kwh())),
        usage("circulation_pump", "Zirkulationspumpe", "kWh", |f| f.input.circulation_pump.as_ref().map(|e| e.total_kwh())),
        usage("cold", "Kaltwasser", "m³", |f| Some(f.tenant_water.cold)),
        usage("warm", "Warmwasser", "m³", |f| Some(f.tenant_water.warm)),
    ];
    // a price does not grow with the length of the period
    if let (Some(p), Some(c)) = (price(previous), price(current)) {
        rows.push(Some(plain.change("price", "Strompreis (Durchschnitt)", "€/kWh", Some(p), Some(c))));
    }

    let mut balance = plain.change("balance", "Ergebnis", "€", Some(previous.balance), Some(current.balance));
    balance.percent = None;

    Comparison {
        previous_days,
        current_days,
        per_day,
        costs,
        total: scale.change("total", "Gesamtkosten", "€", Some(previous.total), Some(current.total)),
        paid: scale.change("paid", "Vorauszahlungen", "€", Some(previous.paid), Some(current.paid)),
        balance,
        usage: rows.into_iter().flatten().collect(),
    }
}

/// "Warmwasser: 12 % weniger als im Vorjahr."
pub fn sentence(change: &Change, per_day: bool) -> String {
    let name = &change.name;
    let basis = if per_day { " pro Tag" } else { "" };
    match (change.status, change.percent) {
        (Status::New, _) => format!("{name}: neu in dieser Abrechnung."),
        (Status::Dropped, _) => format!("{name}: entfällt."),
        (_, Some(percent)) => {
            let whole = percent.abs().round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
            if whole.is_zero() {
                format!("{name}:{basis} etwa wie im Vorjahr.", basis = basis)
            } else {
                let word = if percent > Decimal::ZERO { "mehr" } else { "weniger" };
                format!("{name}: {whole} % {word}{basis} als im Vorjahr.")
            }
        }
        (_, None) => format!("{name}: im Vorjahr 0."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::{Energy, calculate, tests::{date, sample}};
    use rust_decimal::dec;

    fn cost<'a>(c: &'a Comparison, id: &str) -> &'a Change {
        c.costs.iter().find(|x| x.id == id).unwrap()
    }

    #[test]
    fn same_length() {
        let before = calculate(sample()).unwrap();
        let mut input = sample();
        (input.start, input.end) = (date(2028, 3, 1), date(2029, 2, 28));
        input.heating.cost = dec!(792);
        let c = compare(&before, &calculate(input).unwrap());
        assert!(!c.per_day); // 366 and 365 days
        let heating = cost(&c, "heating");
        assert_eq!((heating.difference, heating.percent), (Some(dec!(-108)), Some(dec!(-12))));
        assert_eq!(sentence(heating, false), "Heizung: 12 % weniger als im Vorjahr.");
        assert_eq!(sentence(cost(&c, "water"), false), "Wasser und Abwasser: etwa wie im Vorjahr.");
        assert_eq!(c.balance.percent, None);
    }

    #[test]
    fn unequal_length_compares_per_day() {
        let mut input = sample();
        (input.start, input.end) = (date(2027, 1, 1), date(2027, 4, 10)); // 100 days
        let before = calculate(input.clone()).unwrap();
        (input.start, input.end) = (date(2027, 4, 11), date(2027, 10, 27)); // 200 days
        input.heating.cost = dec!(900);
        let c = compare(&before, &calculate(input).unwrap());
        assert!(c.per_day);
        assert_eq!(cost(&c, "heating").difference, Some(dec!(0)));
        assert_eq!(cost(&c, "heating").percent, Some(dec!(-50)));
        assert_eq!(sentence(cost(&c, "heating"), true), "Heizung: 50 % weniger pro Tag als im Vorjahr.");
        // the price itself is not scaled
        assert_eq!(c.usage.iter().find(|u| u.id == "price").unwrap().percent, Some(dec!(0)));
    }

    #[test]
    fn new_dropped_and_zero_items() {
        let mut input = sample();
        input.heating = Energy::default();
        let before = calculate(input).unwrap();
        let mut input = sample();
        input.fixed.clear();
        input.household = Some(Energy { kwh: dec!(10), cost: dec!(3), corrections: vec![] });
        let c = compare(&before, &calculate(input).unwrap());
        assert_eq!(cost(&c, "household").status, Status::New);
        assert_eq!(cost(&c, "household").percent, None);
        assert_eq!(cost(&c, "fixed:1").status, Status::Dropped);
        // heating was switched off before, now it is back
        assert_eq!(cost(&c, "heating").status, Status::New);
    }
}
