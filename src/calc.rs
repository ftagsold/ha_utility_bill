//! Bill calculation. Pure functions, no IO.

use chrono::{Datelike, Days, Months, NaiveDate};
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
    /// Which bill line it adjusts: heating, hot_water, household, water, or fixed:<uuid>.
    #[serde(default)]
    pub target: String,
    /// Only electricity corrections carry kWh; for water and fixed costs it is zero.
    pub kwh: Decimal,
    pub cost: Decimal,
    pub note: String,
}

/// Sum of the corrections that adjust one bill line.
pub fn correction_cost(corrections: &[Correction], target: &str) -> Decimal {
    corrections.iter().filter(|c| c.target == target).map(|c| c.cost).sum()
}

/// How a left-over amount is shared: the tenant's units out of the total. Fully tenant = 1/1,
/// fully landlord = 0/1, by key = free units. Reused for the heat pump and the main water meter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Split {
    pub tenant_units: Decimal,
    pub total_units: Decimal,
}

impl Default for Split {
    fn default() -> Self {
        // nothing lands on the tenant until the landlord picks a split
        Self { tenant_units: Decimal::ZERO, total_units: Decimal::ONE }
    }
}

/// One main water meter: its reading, the sub-meters assigned to it (tenant and total), and how its
/// difference to those sub-meters is shared.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MainWater {
    /// As the bill names it.
    #[serde(default)]
    pub name: String,
    pub reading: Decimal,
    pub tenant_subs: Decimal,
    pub total_subs: Decimal,
    #[serde(default)]
    pub split: Split,
}

/// The tenant's part of an amount under a split.
pub fn allocate(amount: Decimal, split: Split) -> Decimal {
    if split.total_units <= Decimal::ZERO {
        Decimal::ZERO
    } else {
        amount * split.tenant_units / split.total_units
    }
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
    /// Corrections for the water line and the fixed costs (electricity ones ride on their `Energy`).
    #[serde(default)]
    pub corrections: Vec<Correction>,
    /// Upstream heat-pump total meter. It is authoritative for the pump's electricity: heating and
    /// hot water only give the split, the rest (circulation pump, standby) goes by `pump_split`.
    #[serde(default)]
    pub pump: Option<Energy>,
    #[serde(default)]
    pub pump_split: Split,
    /// Heating circulator (Umwälzpumpe), billed with heating. Inside the pump total if there is one.
    #[serde(default)]
    pub heating_pump: Option<Energy>,
    /// Hot water circulation pump (Zirkulationspumpe), shared like hot water.
    #[serde(default)]
    pub circulation_pump: Option<Energy>,
    /// Main water meters, empty if none. Each is authoritative for its sub-meters; its difference is
    /// shared by its own split. With any main meter the water line's total is the sum of their readings.
    #[serde(default)]
    pub main_water: Vec<MainWater>,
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
    /// Total meters against their sub-meters, so the bill can show where the rest went.
    #[serde(default)]
    pub differences: Vec<Difference>,
}

/// What a total meter counted beyond its sub-meters, and how much of it the tenants carry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    /// "pump" for the heat pump, "water" for a main water meter.
    pub id: String,
    pub name: String,
    pub unit: String,
    /// What the total meter counted.
    pub total: Decimal,
    /// What its sub-meters counted together.
    pub measured: Decimal,
    /// Never negative, a total meter below its sub-meters scales them down instead.
    pub difference: Decimal,
    pub tenant_units: Decimal,
    pub total_units: Decimal,
    /// Tenants' part of the difference, in `unit`.
    pub tenant: Decimal,
    /// What that part costs them, already inside a bill line.
    pub tenant_cost: Decimal,
    /// The sub-meters counted more than the total meter and were scaled down to it.
    pub scaled: bool,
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

/// Amount of a cost per month, quarter or year, from this day on until a later entry replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    pub from: NaiveDate,
    /// Months one amount covers: 1, 3 or 12.
    pub every: u32,
    pub amount: Decimal,
}

/// What the rates add up to in the period. Each amount covers its months counted from the day the rate
/// starts, a day is worth its share of them.
pub fn charged(rates: &[Rate], start: NaiveDate, end: NaiveDate) -> Decimal {
    let mut sorted = rates.to_vec();
    sorted.sort_by_key(|r| r.from);
    let mut sum = Decimal::ZERO;
    for (i, rate) in sorted.iter().enumerate() {
        // valid until the next one starts
        let last = sorted.get(i + 1).map_or(end, |next| end.min(next.from.pred_opt().expect("after a rate")));
        let first = start.max(rate.from);
        let mut slot = rate.from;
        let mut k = 0;
        while slot <= last {
            k += 1;
            let next = rate.from + Months::new(rate.every * k);
            let overlap = days(first.max(slot), last.min(next.pred_opt().expect("after the slot"))).max(0);
            sum += rate.amount * Decimal::from(overlap) / Decimal::from((next - slot).num_days());
            slot = next;
        }
    }
    sum
}

/// Days at the start of the period without any amount, first and last day.
pub fn uncharged(rates: &[Rate], start: NaiveDate, end: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let first = rates.iter().map(|r| r.from).min().unwrap_or(end + Days::new(1));
    (first > start).then(|| (start, end.min(first.pred_opt().expect("after the start"))))
}

/// Electricity meter read by hand, at the start of the day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub day: NaiveDate,
    pub value: Decimal,
}

/// Price per kWh from this day on, until a later entry replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub from: NaiveDate,
    pub price: Decimal,
}

pub fn price_at(prices: &[Price], day: NaiveDate) -> Option<Decimal> {
    prices.iter().filter(|p| p.from <= day).max_by_key(|p| p.from).map(|p| p.price)
}

/// Usage between two readings, spread evenly over the days in between, each day at its own price.
/// Gives kWh and cost per day, None if a day has no price.
pub fn spread(points: &[Point], prices: &[Price]) -> Option<Vec<(NaiveDate, Decimal, Decimal)>> {
    let mut result = vec![];
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let count = (b.day - a.day).num_days();
        let used = b.value - a.value;
        // rounded the same way on both sides, so the days add up to the exact usage
        let part = |i: i64| (used * Decimal::from(i) / Decimal::from(count)).round_dp(12);
        for (i, day) in a.day.iter_days().take(count.max(0) as usize).enumerate() {
            let i = i as i64;
            let kwh = part(i + 1) - part(i);
            result.push((day, kwh, kwh * price_at(prices, day)?));
        }
    }
    Some(result)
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
        ("Umwälzpumpe", input.heating_pump.as_ref()),
        ("Zirkulationspumpe", input.circulation_pump.as_ref()),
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

    // the heat-pump total meter is authoritative; heating and hot water only give the split, the
    // rest goes by pump_split. If their sum exceeds the meter (impossible), scale them down to it.
    // the circulators ride along: the heating one with heating, the warm water one with hot water
    let extra = |e: &Option<Energy>| e.as_ref().map_or(Decimal::ZERO, Energy::total_cost);
    let heat = input.heating.total_cost() + extra(&input.heating_pump);
    let hw = input.hot_water.total_cost() + extra(&input.circulation_pump);
    let (heat_cost, hw_cost, pump_rest) = match &input.pump {
        Some(pump) => {
            let combined = heat + hw;
            let total = pump.total_cost();
            if combined <= total {
                (heat, hw, total - combined)
            } else {
                let f = total / combined;
                (heat * f, hw * f, Decimal::ZERO)
            }
        }
        None => (heat, hw, Decimal::ZERO),
    };
    let heat_kwh = input.heating.total_kwh() + input.heating_pump.as_ref().map_or(Decimal::ZERO, Energy::total_kwh);

    // the main water meter is authoritative for the house total; the difference to the sub-meters
    // goes by water_split, or the sub-meters are scaled down if they exceed the main (impossible).
    let (water_tenant, water_total) = if input.main_water.is_empty() {
        (tenant_water.sum(), house_water.sum())
    } else {
        let mut tenant = Decimal::ZERO;
        let mut total = Decimal::ZERO;
        for m in &input.main_water {
            total += m.reading;
            if m.reading >= m.total_subs {
                tenant += m.tenant_subs + allocate(m.reading - m.total_subs, m.split);
            } else if m.total_subs > Decimal::ZERO {
                // impossible: the meter reads less than its sub-meters, scale them down to it
                tenant += m.tenant_subs * m.reading / m.total_subs;
            }
        }
        (tenant, total)
    };

    let energy_kwh = |main: &Energy, extra: &Option<Energy>| main.total_kwh() + extra.as_ref().map_or(Decimal::ZERO, Energy::total_kwh);
    let mut lines = vec![];
    // a source that is switched off leaves no line behind, not even one with zero
    if !(heat_cost.is_zero() && heat_kwh.is_zero()) {
        // the heat pump heats the tenants' part only
        let mut heating = split("heating", "Heizung", heat_cost, "Verbrauch kWh", heat_kwh.max(Decimal::ONE), heat_kwh.max(Decimal::ONE));
        heating.tenant_units = heat_kwh;
        heating.total_units = heat_kwh;
        lines.push(heating);
    }
    if !(hw_cost.is_zero() && energy_kwh(&input.hot_water, &input.circulation_pump).is_zero()) {
        lines.push(split("hot_water", "Warmwasser", hw_cost, "Warmwasser m³", tenant_water.warm, house_water.warm));
    }
    lines.push(split(
        "water",
        "Wasser und Abwasser",
        input.water_invoice + correction_cost(&input.corrections, "water"),
        "Wasser gesamt m³",
        water_tenant,
        water_total,
    ));
    if pump_rest > Decimal::ZERO {
        lines.push(split("pump", "Wärmepumpe (sonstiges)", pump_rest, "Verteilung", input.pump_split.tenant_units, input.pump_split.total_units));
    }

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
        let id = format!("fixed:{}", fixed.id);
        let amount = fixed.amount + correction_cost(&input.corrections, &id);
        lines.push(split(&id, &fixed.name, amount, &fixed.key, fixed.tenant_units, fixed.total_units));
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
    let differences = differences(&input, &lines, water_total, energy_kwh(&input.heating, &input.heating_pump) + energy_kwh(&input.hot_water, &input.circulation_pump));
    Ok(Figures { input, lines, tenant_water, house_water, total, paid, balance: total - paid, differences })
}

fn differences(input: &BillInput, lines: &[Line], water_total: Decimal, pump_measured: Decimal) -> Vec<Difference> {
    let line = |id: &str| lines.iter().find(|l| l.id == id);
    let mut out = vec![];
    if let Some(pump) = &input.pump {
        let total = pump.total_kwh();
        // before any scaling: what heating, hot water and the circulators cost on their own
        let extra = |e: &Option<Energy>| e.as_ref().map_or(Decimal::ZERO, Energy::total_cost);
        let combined = input.heating.total_cost() + input.hot_water.total_cost() + extra(&input.heating_pump) + extra(&input.circulation_pump);
        // scaled down means no rest at all, whatever the kWh say
        let difference = if pump.total_cost() < combined { Decimal::ZERO } else { (total - pump_measured).max(Decimal::ZERO) };
        out.push(Difference {
            id: "pump".into(),
            name: "Wärmepumpe".into(),
            unit: "kWh".into(),
            total,
            measured: pump_measured,
            difference,
            tenant_units: input.pump_split.tenant_units,
            total_units: input.pump_split.total_units,
            tenant: allocate(difference, input.pump_split),
            // the rest is billed as its own line, its share is exact
            tenant_cost: line("pump").map_or(Decimal::ZERO, |l| l.share),
            scaled: pump.total_cost() < combined,
        });
    }
    let water = line("water").map_or(Decimal::ZERO, |l| l.total);
    for m in &input.main_water {
        let difference = (m.reading - m.total_subs).max(Decimal::ZERO);
        let tenant = allocate(difference, m.split);
        out.push(Difference {
            id: "water".into(),
            name: if m.name.is_empty() { "Hauptwasserzähler".into() } else { m.name.clone() },
            unit: "m³".into(),
            total: m.reading,
            measured: m.total_subs,
            difference,
            tenant_units: m.split.tenant_units,
            total_units: m.split.total_units,
            tenant,
            // part of the water line: its share of the tenants' cubic metres
            tenant_cost: if water_total > Decimal::ZERO { cents(water * tenant / water_total) } else { Decimal::ZERO },
            scaled: m.reading < m.total_subs,
        });
    }
    out.retain(|d| d.difference > Decimal::ZERO || d.scaled);
    out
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
            corrections: vec![],
            pump: None,
            pump_split: Split::default(),
            heating_pump: None,
            circulation_pump: None,
            main_water: vec![],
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
        // no electricity for heating, no line for it
        assert!(f.lines.iter().all(|l| l.id != "heating"));
    }

    #[test]
    fn corrections_are_billed() {
        let mut input = sample();
        input.heating.corrections.push(Correction { target: "heating".into(), kwh: dec!(100), cost: dec!(30), note: "Nachtrag".into() });
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "heating"), dec!(930));
        assert_eq!(f.lines[0].tenant_units, dec!(3100));
    }

    #[test]
    fn a_water_correction_lowers_the_water_line() {
        let mut input = sample();
        // a refund from the water supplier
        input.corrections.push(Correction { target: "water".into(), kwh: dec!(0), cost: dec!(-80), note: "Rückzahlung".into() });
        let base = calculate(sample()).unwrap();
        let f = calculate(input).unwrap();
        // tenant share of water drops by its ratio of the 80
        assert!(share(&f, "water") < share(&base, "water"));
    }

    #[test]
    fn a_fixed_correction_hits_only_that_cost() {
        let mut input = sample();
        input.corrections.push(Correction { target: "fixed:1".into(), kwh: dec!(0), cost: dec!(100), note: "Nachzahlung".into() });
        let base = calculate(sample()).unwrap();
        let f = calculate(input).unwrap();
        // Grundsteuer 500 + 100 = 600, tenant 80/200 → +40
        assert_eq!(share(&f, "fixed:1") - share(&base, "fixed:1"), dec!(40));
        assert_eq!(share(&f, "water"), share(&base, "water"));
    }

    fn full_tenant() -> Split {
        Split { tenant_units: dec!(1), total_units: dec!(1) }
    }

    #[test]
    fn pump_rest_becomes_its_own_line() {
        let mut input = sample();
        // heating 900 + hot water 300 = 1200; meter says 1500 → rest 300
        input.pump = Some(energy(dec!(0), dec!(1500)));
        input.pump_split = full_tenant();
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "pump"), dec!(300));
        // fully landlord keeps it off the tenant
        let mut input = sample();
        input.pump = Some(energy(dec!(0), dec!(1500)));
        input.pump_split = Split { tenant_units: dec!(0), total_units: dec!(1) };
        assert_eq!(share(&calculate(input).unwrap(), "pump"), dec!(0));
    }

    #[test]
    fn circulators_join_heating_and_hot_water() {
        let mut input = sample();
        input.heating_pump = Some(energy(dec!(200), dec!(60)));
        input.circulation_pump = Some(energy(dec!(100), dec!(40)));
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "heating"), dec!(960));
        // hot water 300 + 40, tenants used 20 of 60 m³ warm
        assert_eq!(share(&f, "hot_water"), dec!(113.33));
        let heating = f.lines.iter().find(|l| l.id == "heating").unwrap();
        assert_eq!(heating.total_units, dec!(3200));
    }

    #[test]
    fn switched_off_sources_leave_no_line() {
        let mut input = sample();
        input.heating = energy(dec!(0), dec!(0));
        input.hot_water = energy(dec!(0), dec!(0));
        let f = calculate(input).unwrap();
        assert!(f.lines.iter().all(|l| l.id != "heating" && l.id != "hot_water"));
        assert_eq!(share(&f, "water"), share(&calculate(sample()).unwrap(), "water"));
    }

    #[test]
    fn circulators_shrink_the_pump_rest() {
        let mut input = sample();
        input.pump = Some(energy(dec!(0), dec!(1500)));
        input.pump_split = full_tenant();
        input.heating_pump = Some(energy(dec!(0), dec!(60)));
        input.circulation_pump = Some(energy(dec!(0), dec!(40)));
        assert_eq!(share(&calculate(input).unwrap(), "pump"), dec!(200));
    }

    #[test]
    fn pump_below_the_sum_scales_down() {
        let mut input = sample();
        // meter says 600 but sub-meters add to 1200 → scale by 0.5
        input.pump = Some(energy(dec!(0), dec!(600)));
        let f = calculate(input).unwrap();
        assert_eq!(share(&f, "heating"), dec!(450));
        assert!(f.lines.iter().all(|l| l.id != "pump"));
    }

    #[test]
    fn main_water_meter_shares_the_difference() {
        let mut input = sample();
        // one main meter over all subs: tenant subs 60, total subs 160, reading 200 → 40 extra, fully tenant
        input.main_water = vec![MainWater { name: String::new(), reading: dec!(200), tenant_subs: dec!(60), total_subs: dec!(160), split: full_tenant() }];
        let f = calculate(input).unwrap();
        // water 800; tenant 60 + 40 = 100 of 200 → 400 (base without a main meter is 300)
        assert_eq!(share(&f, "water"), dec!(400));
        assert_eq!(share(&calculate(sample()).unwrap(), "water"), dec!(300));
    }

    #[test]
    fn differences_show_what_the_tenants_carry() {
        assert!(calculate(sample()).unwrap().differences.is_empty());

        let mut input = sample();
        let half = Split { tenant_units: dec!(1), total_units: dec!(2) };
        input.main_water = vec![MainWater { name: "Keller".into(), reading: dec!(170), tenant_subs: dec!(60), total_subs: dec!(160), split: half }];
        let f = calculate(input).unwrap();
        let d = &f.differences[0];
        assert_eq!((d.name.as_str(), d.difference, d.tenant), ("Keller", dec!(10), dec!(5)));
        // water 800 over 170 m³, 5 of them the tenants' part of the difference
        assert_eq!(d.tenant_cost, dec!(23.53));

        let mut input = sample();
        input.pump = Some(Energy { kwh: dec!(4500), cost: dec!(1500), corrections: vec![] });
        input.pump_split = full_tenant();
        let f = calculate(input).unwrap();
        let d = &f.differences[0];
        // heating 3000 + hot water 1000 kWh measured, 500 kWh rest, fully the tenants'
        assert_eq!((d.measured, d.difference, d.tenant, d.tenant_cost), (dec!(4000), dec!(500), dec!(500), share(&f, "pump")));
        assert!(!d.scaled);
    }

    #[test]
    fn two_main_meters_use_their_own_split() {
        let mut input = sample();
        // one all-tenant main, one all-landlord main; readings carry a 20 extra each
        input.main_water = vec![
            MainWater { name: String::new(), reading: dec!(100), tenant_subs: dec!(60), total_subs: dec!(80), split: full_tenant() },
            MainWater { name: String::new(), reading: dec!(100), tenant_subs: dec!(0), total_subs: dec!(80), split: Split { tenant_units: dec!(0), total_units: dec!(1) } },
        ];
        let f = calculate(input).unwrap();
        // total 200; tenant = (60+20) + (0+0) = 80 of 200 → 800*80/200 = 320
        assert_eq!(share(&f, "water"), dec!(320));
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

    fn rate(from: NaiveDate, every: u32, amount: Decimal) -> Rate {
        Rate { from, every, amount }
    }

    #[test]
    fn rates_hold_until_a_new_one() {
        let (start, end) = (date(2027, 3, 1), date(2028, 2, 29));
        // monthly, a higher amount from July on
        let monthly = [rate(date(2027, 1, 1), 1, dec!(50)), rate(date(2027, 7, 1), 1, dec!(60))];
        assert_eq!(charged(&monthly, start, end), dec!(680)); // 4 * 50 + 8 * 60
        // quarters of the water works start in February: one month of the first quarter belongs here
        assert_eq!(cents(charged(&[rate(date(2027, 2, 1), 3, dec!(90))], start, end)), dec!(360.69)); // 61/89 * 90 + 3 * 90 + 29/90 * 90
        // a yearly amount from January counts by days in each calendar year
        let yearly = charged(&[rate(date(2027, 1, 1), 12, dec!(365))], start, end);
        assert_eq!(cents(yearly), dec!(365.84)); // 306/365 * 365 + 60/366 * 365
        // changed in the middle of a quarter: the old quarter counts until the change
        let changed = [rate(date(2027, 3, 1), 3, dec!(92)), rate(date(2027, 4, 1), 1, dec!(10))];
        assert_eq!(cents(charged(&changed, start, end)), dec!(141.00)); // 31/92 * 92 + 11 * 10
        assert_eq!(uncharged(&monthly, start, end), None);
        assert_eq!(uncharged(&monthly[1..], start, end), Some((start, date(2027, 6, 30))));
        assert_eq!(uncharged(&[], start, end), Some((start, end)));
        assert_eq!(charged(&[], start, end), dec!(0));
    }

    #[test]
    fn manual_meters_are_spread_over_the_days() {
        let prices = [Price { from: date(2027, 1, 1), price: dec!(0.30) }, Price { from: date(2027, 1, 3), price: dec!(0.40) }];
        let points = [
            Point { day: date(2027, 1, 1), value: dec!(100) },
            Point { day: date(2027, 1, 4), value: dec!(110) },
            Point { day: date(2027, 1, 5), value: dec!(112) },
        ];
        let days = spread(&points, &prices).unwrap();
        assert_eq!(days.len(), 4);
        assert_eq!(days.iter().map(|d| d.1).sum::<Decimal>(), dec!(12));
        // 3.33 at 0.30 twice, 3.33 and 2 at 0.40
        assert_eq!(days.iter().map(|d| d.2).sum::<Decimal>().round_dp(2), dec!(4.13));
        assert_eq!(days[3], (date(2027, 1, 4), dec!(2), dec!(0.80)));
        assert_eq!(spread(&points, &prices[1..]), None);
        assert_eq!(spread(&points[..1], &[]), Some(vec![]));
    }

    #[test]
    fn snapshot_survives_json() {
        let f = calculate(sample()).unwrap();
        let back: Figures = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!((back.total, back.lines), (f.total, f.lines));
    }
}
