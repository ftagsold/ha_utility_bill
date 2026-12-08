//! Bill calculation. Pure functions, no IO.

use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Party {
    Landlord,
    Tenant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Water {
    Cold,
    Warm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub kwh: Decimal,
    pub cost: Decimal,
    pub note: String,
}

/// Electricity of one period. `cost` already uses the price at the time of consumption.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Energy {
    pub kwh: Decimal,
    pub cost: Decimal,
    pub corrections: Vec<Correction>,
}

impl Energy {
    pub fn total_kwh(&self) -> Decimal {
        self.kwh + self.corrections.iter().map(|c| c.kwh).sum::<Decimal>()
    }

    pub fn total_cost(&self) -> Decimal {
        self.cost + self.corrections.iter().map(|c| c.cost).sum::<Decimal>()
    }
}

/// One physical meter between two readings. A replaced meter adds a second segment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    pub start: Decimal,
    pub end: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaterMeter {
    pub room: String,
    pub party: Party,
    pub water: Water,
    pub segments: Vec<Segment>,
}

impl WaterMeter {
    pub fn usage(&self) -> Decimal {
        self.segments.iter().map(|s| s.end - s.start).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixedCost {
    /// Stays the same across periods, so bills can be compared.
    pub id: String,
    pub name: String,
    pub amount: Decimal,
    /// What the units are: m², persons, percent.
    pub key: String,
    pub tenant_units: Decimal,
    pub total_units: Decimal,
}

/// Valid from this month on, until a later entry replaces it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownPayment {
    pub from: NaiveDate,
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillInput {
    pub start: NaiveDate,
    /// Last day, inclusive.
    pub end: NaiveDate,
    pub heating: Energy,
    pub hot_water: Energy,
    /// None until the smart meter exists.
    pub household: Option<Energy>,
    pub meters: Vec<WaterMeter>,
    pub water_invoice: Decimal,
    pub fixed: Vec<FixedCost>,
    pub down_payments: Vec<DownPayment>,
    /// What the tenants actually paid, if it differs from the agreed amounts.
    pub paid_override: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub name: String,
    /// Cost of the whole house.
    pub total: Decimal,
    pub key: String,
    pub tenant_units: Decimal,
    pub total_units: Decimal,
    /// What the tenants pay, rounded to cents.
    pub share: Decimal,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Volumes {
    pub cold: Decimal,
    pub warm: Decimal,
}

impl Volumes {
    pub fn sum(&self) -> Decimal {
        self.cold + self.warm
    }
}

/// Result of a bill, stored as a snapshot and never recalculated.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Figures {
    pub input: BillInput,
    pub lines: Vec<Line>,
    pub tenant_water: Volumes,
    pub house_water: Volumes,
    pub total: Decimal,
    pub paid: Decimal,
    /// Positive: tenants owe money. Negative: refund.
    pub balance: Decimal,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum CalcError {
    #[error("Der Zeitraum muss am Ende nach dem Anfang liegen und darf höchstens 12 Monate dauern.")]
    Period,
    #[error("Zähler {0}: Der Endstand liegt unter dem Anfangsstand.")]
    MeterBackwards(String),
    #[error("Es wurde kein Wasserverbrauch gemessen, die Kosten lassen sich nicht aufteilen.")]
    NoWater,
    #[error("Es wurde kein Warmwasserverbrauch gemessen, die Kosten lassen sich nicht aufteilen.")]
    NoWarmWater,
    #[error("{0}: Der Verteilerschlüssel ist ungültig.")]
    Units(String),
    #[error("{0}: Der Betrag darf nicht negativ sein.")]
    Negative(String),
}

pub fn cents(value: Decimal) -> Decimal {
    let mut rounded = value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    rounded.rescale(2);
    rounded
}

pub fn days(start: NaiveDate, end: NaiveDate) -> i64 {
    (end - start).num_days() + 1
}

pub fn valid_period(start: NaiveDate, end: NaiveDate) -> bool {
    end > start && start.checked_add_months(Months::new(12)).is_some_and(|limit| end < limit)
}

pub fn volumes<'a>(meters: impl IntoIterator<Item = &'a WaterMeter>) -> Volumes {
    let mut result = Volumes::default();
    for meter in meters {
        match meter.water {
            Water::Cold => result.cold += meter.usage(),
            Water::Warm => result.warm += meter.usage(),
        }
    }
    result
}

/// Amount valid in a month, zero before the first entry.
pub fn down_payment_at(payments: &[DownPayment], month: NaiveDate) -> Decimal {
    payments
        .iter()
        .filter(|p| p.from <= month)
        .max_by_key(|p| p.from)
        .map_or(Decimal::ZERO, |p| p.amount)
}

/// Agreed down payments, due on the first of each month that lies in the period.
pub fn down_payments_due(payments: &[DownPayment], start: NaiveDate, end: NaiveDate) -> Decimal {
    let mut month = start.with_day(1).expect("every month has a first day");
    let mut sum = Decimal::ZERO;
    while month <= end {
        if month >= start {
            sum += down_payment_at(payments, month);
        }
        month = month + Months::new(1);
    }
    sum
}

/// Costs of one average month, rounded up to full 5 €.
pub fn suggested_down_payment(total: Decimal, start: NaiveDate, end: NaiveDate) -> Decimal {
    // a full 12 month period counts as exactly one year, leap day or not
    let year = days(start, start + Months::new(12) - chrono::Days::new(1));
    let monthly = total * Decimal::from(year) / Decimal::from(days(start, end) * 12);
    let five = Decimal::from(5);
    // round first, so that repeating decimals do not push the amount up a step
    ((monthly.round_dp(6) / five).ceil() * five).max(Decimal::ZERO)
}

fn split(id: &str, name: &str, total: Decimal, key: &str, tenant: Decimal, house: Decimal) -> Line {
    Line {
        id: id.into(),
        name: name.into(),
        total: cents(total),
        key: key.into(),
        tenant_units: tenant,
        total_units: house,
        // multiply first, the division may not be exact
        share: cents(cents(total) * tenant / house),
    }
}

pub fn calculate(input: BillInput) -> Result<Figures, CalcError> {
    if !valid_period(input.start, input.end) {
        return Err(CalcError::Period);
    }
    for meter in &input.meters {
        if meter.segments.iter().any(|s| s.end < s.start) {
            return Err(CalcError::MeterBackwards(meter.room.clone()));
        }
    }
    let energies = [
        ("Heizung", Some(&input.heating)),
        ("Warmwasser", Some(&input.hot_water)),
        ("Haushaltsstrom", input.household.as_ref()),
    ];
    for (name, energy) in energies {
        if energy.is_some_and(|e| e.total_cost() < Decimal::ZERO || e.total_kwh() < Decimal::ZERO) {
            return Err(CalcError::Negative(name.into()));
        }
    }
    if input.water_invoice < Decimal::ZERO {
        return Err(CalcError::Negative("Wasser und Abwasser".into()));
    }

    let house_water = volumes(&input.meters);
    let tenant_water = volumes(input.meters.iter().filter(|m| m.party == Party::Tenant));
    if house_water.sum().is_zero() {
        return Err(CalcError::NoWater);
    }
    if house_water.warm.is_zero() {
        return Err(CalcError::NoWarmWater);
    }

    let mut lines = vec![
        // the heat pump heats the tenants' part only
        split(
            "heating",
            "Heizung",
            input.heating.total_cost(),
            "Verbrauch kWh",
            input.heating.total_kwh().max(Decimal::ONE),
            input.heating.total_kwh().max(Decimal::ONE),
        ),
        split(
            "hot_water",
            "Warmwasser",
            input.hot_water.total_cost(),
            "Warmwasser m³",
            tenant_water.warm,
            house_water.warm,
        ),
        split(
            "water",
            "Wasser und Abwasser",
            input.water_invoice,
            "Wasser gesamt m³",
            tenant_water.sum(),
            house_water.sum(),
        ),
    ];
    lines[0].tenant_units = input.heating.total_kwh();
    lines[0].total_units = input.heating.total_kwh();

    if let Some(household) = &input.household {
        let kwh = household.total_kwh();
        let mut line = split(
            "household",
            "Haushaltsstrom",
            household.total_cost(),
            "Verbrauch kWh",
            Decimal::ONE,
            Decimal::ONE,
        );
        line.tenant_units = kwh;
        line.total_units = kwh;
        lines.push(line);
    }

    for fixed in &input.fixed {
        if fixed.total_units <= Decimal::ZERO
            || fixed.tenant_units < Decimal::ZERO
            || fixed.tenant_units > fixed.total_units
        {
            return Err(CalcError::Units(fixed.name.clone()));
        }
        if fixed.amount < Decimal::ZERO {
            return Err(CalcError::Negative(fixed.name.clone()));
        }
        lines.push(split(
            &format!("fixed:{}", fixed.id),
            &fixed.name,
            fixed.amount,
            &fixed.key,
            fixed.tenant_units,
            fixed.total_units,
        ));
    }

    let total = cents(lines.iter().map(|l| l.share).sum());
    let paid = cents(
        input
            .paid_override
            .unwrap_or_else(|| down_payments_due(&input.down_payments, input.start, input.end)),
    );
    if paid < Decimal::ZERO {
        return Err(CalcError::Negative("Vorauszahlungen".into()));
    }
    Ok(Figures { input, lines, tenant_water, house_water, total, paid, balance: total - paid })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rust_decimal::dec;

    pub fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn meter(room: &str, party: Party, water: Water, start: Decimal, end: Decimal) -> WaterMeter {
        WaterMeter { room: room.into(), party, water, segments: vec![Segment { start, end }] }
    }

    fn energy(kwh: Decimal, cost: Decimal) -> Energy {
        Energy { kwh, cost, corrections: vec![] }
    }

    pub fn sample() -> BillInput {
        BillInput {
            start: date(2027, 3, 1),
            end: date(2028, 2, 29),
            heating: energy(dec!(3000), dec!(900)),
            hot_water: energy(dec!(1000), dec!(300)),
            household: None,
            meters: vec![
                meter("Bad", Party::Tenant, Water::Cold, dec!(10), dec!(50)),
                meter("Bad", Party::Tenant, Water::Warm, dec!(5), dec!(25)),
                meter("Küche", Party::Landlord, Water::Cold, dec!(100), dec!(160)),
                meter("Küche", Party::Landlord, Water::Warm, dec!(0), dec!(40)),
            ],
            water_invoice: dec!(800),
            fixed: vec![FixedCost {
                id: "1".into(),
                name: "Grundsteuer".into(),
                amount: dec!(500),
                key: "m²".into(),
                tenant_units: dec!(80),
                total_units: dec!(200),
            }],
            down_payments: vec![DownPayment { from: date(2027, 1, 1), amount: dec!(130) }],
            paid_override: None,
        }
    }

    fn share(figures: &Figures, id: &str) -> Decimal {
        figures.lines.iter().find(|l| l.id == id).unwrap().share
    }

    #[test]
    fn complete_bill_matches_hand_calculation() {
        let f = calculate(sample()).unwrap();
        assert_eq!(share(&f, "heating"), dec!(900)); // all
        assert_eq!(share(&f, "hot_water"), dec!(100)); // 300 * 20/60
        assert_eq!(share(&f, "water"), dec!(300)); // 800 * 60/160
        assert_eq!(share(&f, "fixed:1"), dec!(200)); // 500 * 80/200
        assert_eq!(f.total, dec!(1500));
        assert_eq!(f.paid, dec!(1560)); // 12 * 130
        assert_eq!(f.balance, dec!(-60));
    }

    #[test]
    fn household_appears_only_with_smart_meter() {
        let mut input = sample();
        assert!(calculate(input.clone()).unwrap().lines.iter().all(|l| l.id != "household"));
        input.household = Some(energy(dec!(2000), dec!(611.115)));
        assert_eq!(share(&calculate(input).unwrap(), "household"), dec!(611.12));
    }

    #[test]
    fn no_heating_is_fine() {
        let mut input = sample();
        input.heating = Energy::default();
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "heating"), dec!(0));
        assert_eq!(f.lines[0].total_units, dec!(0));
    }

    #[test]
    fn corrections_are_billed() {
        let mut input = sample();
        input.heating.corrections.push(Correction { kwh: dec!(100), cost: dec!(30), note: "Nachtrag".into() });
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "heating"), dec!(930));
        assert_eq!(f.lines[0].tenant_units, dec!(3100));
    }

    #[test]
    fn replaced_meter_counts_both_segments() {
        let mut input = sample();
        input.meters[1].segments = vec![
            Segment { start: dec!(5), end: dec!(15) },
            Segment { start: dec!(0), end: dec!(10) },
        ];
        assert_eq!(calculate(input).unwrap().tenant_water.warm, dec!(20));
    }

    #[test]
    fn lines_add_up_to_the_total() {
        let mut input = sample();
        input.hot_water.cost = dec!(100);
        input.water_invoice = dec!(333.33);
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "hot_water"), dec!(33.33));
        assert_eq!(share(&f, "water"), dec!(125.00)); // 124.99875
        assert_eq!(f.total, f.lines.iter().map(|l| l.share).sum::<Decimal>());
    }

    #[test]
    fn impossible_input_is_refused() {
        let with = |change: fn(&mut BillInput)| {
            let mut input = sample();
            change(&mut input);
            calculate(input).unwrap_err()
        };
        assert_eq!(with(|i| i.meters.clear()), CalcError::NoWater);
        assert_eq!(with(|i| i.meters.retain(|m| m.water == Water::Cold)), CalcError::NoWarmWater);
        assert_eq!(with(|i| i.meters[0].segments[0].end = dec!(1)), CalcError::MeterBackwards("Bad".into()));
        assert_eq!(with(|i| i.fixed[0].total_units = dec!(0)), CalcError::Units("Grundsteuer".into()));
        assert_eq!(with(|i| i.fixed[0].tenant_units = dec!(201)), CalcError::Units("Grundsteuer".into()));
        assert_eq!(with(|i| i.water_invoice = dec!(-1)), CalcError::Negative("Wasser und Abwasser".into()));
        assert_eq!(with(|i| i.end = date(2028, 3, 1)), CalcError::Period);
        assert_eq!(with(|i| i.end = i.start), CalcError::Period);
    }

    #[test]
    fn down_payments_follow_changes() {
        let payments = [
            DownPayment { from: date(2027, 7, 1), amount: dec!(150) },
            DownPayment { from: date(2027, 1, 1), amount: dec!(100) },
        ];
        assert_eq!(down_payments_due(&payments, date(2027, 1, 1), date(2027, 12, 31)), dec!(1500));
        // starts in the middle of a month: still twelve payments
        assert_eq!(down_payments_due(&payments, date(2027, 3, 15), date(2028, 3, 14)), dec!(1650));
        assert_eq!(down_payments_due(&[], date(2027, 1, 1), date(2027, 12, 31)), dec!(0));
    }

    #[test]
    fn actually_paid_sum_wins() {
        let mut input = sample();
        input.paid_override = Some(dec!(1000));
        assert_eq!(calculate(input).unwrap().balance, dec!(500));
    }

    #[test]
    fn suggestion_rounds_up_to_five() {
        let (start, end) = (date(2027, 1, 1), date(2027, 12, 31));
        assert_eq!(suggested_down_payment(dec!(1500), start, end), dec!(125));
        assert_eq!(suggested_down_payment(dec!(1500.01), start, end), dec!(130));
        // leap year, still twelve months
        assert_eq!(suggested_down_payment(dec!(1500), date(2027, 3, 1), date(2028, 2, 29)), dec!(125));
        // 73 of 365 days
        assert_eq!(suggested_down_payment(dec!(300), start, date(2027, 3, 14)), dec!(125));
        assert_eq!(suggested_down_payment(dec!(0), start, end), dec!(0));
    }

    #[test]
    fn snapshot_survives_json() {
        let f = calculate(sample()).unwrap();
        let back: Figures = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!((back.total, back.lines), (f.total, f.lines));
    }
}
