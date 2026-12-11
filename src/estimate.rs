//! Is the down payment right? Forecast of the running period. Pure functions, no IO.

use crate::calc::{self, Figures};
use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::{Decimal, dec};
use serde::Serialize;

/// Usual share of a year's heating per month in per mille, January first (VDI 2067).
const HEATING: [Decimal; 12] = [
    dec!(170), dec!(150), dec!(130), dec!(80), dec!(40), dec!(13.3), dec!(13.3), dec!(13.4), dec!(30), dec!(80), dec!(120), dec!(160),
];
/// With less of the period behind us a forecast would be a guess, the last bill is better.
const ENOUGH: Decimal = dec!(0.1);
/// Differences up to this are fine.
const TOLERANCE: Decimal = dec!(0.1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    TooLow,
    Fits,
    TooHigh,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    /// Expected costs of the tenants in the whole period.
    pub total: Decimal,
    /// What they should pay per month.
    pub monthly: Decimal,
    pub verdict: Verdict,
}

pub struct Fixed<'a> {
    /// Same as in the bills.
    pub id: &'a str,
    /// Share of the tenants, if this year's amount is known.
    pub share: Option<Decimal>,
}

pub struct Running<'a> {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub today: NaiveDate,
    pub current: Decimal,
    /// Costs so far, hot water of the whole house.
    pub heating: Decimal,
    pub hot_water: Decimal,
    pub household: Option<Decimal>,
    /// Expected for the whole period, from the amounts entered.
    pub water_invoice: Option<Decimal>,
    pub fixed: &'a [Fixed<'a>],
    /// Last bill of the same tenants.
    pub previous: Option<&'a Figures>,
    /// Everything is entered.
    pub complete: Option<&'a Figures>,
}

/// Part of a year's heating that usually falls into these days.
fn heating_weight(start: NaiveDate, end: NaiveDate) -> Decimal {
    start
        .iter_days()
        .take_while(|d| *d <= end)
        .map(|d| {
            let first = d.with_day(1).expect("every month has a first day");
            let length = (first + chrono::Months::new(1) - first).num_days();
            HEATING[d.month0() as usize] / Decimal::from(length)
        })
        .sum()
}

fn total(r: &Running) -> Option<Decimal> {
    if let Some(figures) = r.complete.filter(|_| r.today > r.end) {
        return Some(figures.total);
    }
    let previous = r.previous?;
    let until = r.today.min(r.end);
    let all = Decimal::from(calc::days(r.start, r.end));
    let passed = Decimal::from(calc::days(r.start, until).max(0)) / all;
    let heated = heating_weight(r.start, until) / heating_weight(r.start, r.end);

    // as last time, for the length of this period
    let scale = all / Decimal::from(calc::days(previous.input.start, previous.input.end));
    let last = |id: &str| previous.lines.iter().find(|l| l.id == id).map(|l| l.share * scale);
    let forecast = |cost: Decimal, part: Decimal, id: &str| if part >= ENOUGH { Some(cost / part) } else { last(id) };
    let warm = previous.tenant_water.warm / previous.house_water.warm;
    let water = previous.tenant_water.sum() / previous.house_water.sum();

    let mut sum = forecast(r.heating, heated, "heating")? + forecast(r.hot_water * warm, passed, "hot_water")?;
    sum += match r.water_invoice {
        Some(invoice) => invoice * water,
        None => last("water")?,
    };
    if let Some(cost) = r.household {
        sum += forecast(cost, passed, "household").unwrap_or_default();
    }
    for f in r.fixed {
        // brand new and without an amount: nothing known yet
        sum += f.share.or_else(|| last(f.id)).unwrap_or_default();
    }
    Some(sum)
}

/// None before the first bill, nobody knows yet how water is shared.
pub fn estimate(r: &Running) -> Option<Estimate> {
    let total = total(r)?;
    let year = calc::days(r.start, r.start + chrono::Months::new(12) - Days::new(1));
    let monthly = total * Decimal::from(year) / Decimal::from(calc::days(r.start, r.end) * 12);
    let verdict = if r.current < monthly * (Decimal::ONE - TOLERANCE) {
        Verdict::TooLow
    } else if r.current > monthly * (Decimal::ONE + TOLERANCE) {
        Verdict::TooHigh
    } else {
        Verdict::Fits
    };
    Some(Estimate { total: calc::cents(total), monthly: calc::cents(monthly), verdict })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::{calculate, tests::{date, sample}};

    /// Last bill: heating 900, hot water 100 (1/3), water 300 (3/8), property tax 200.
    fn last() -> Figures {
        let mut input = sample();
        (input.start, input.end) = (date(2026, 1, 1), date(2026, 12, 31));
        calculate(input).unwrap()
    }

    fn running<'a>(previous: Option<&'a Figures>, fixed: &'a [Fixed<'a>]) -> Running<'a> {
        Running {
            start: date(2027, 1, 1), end: date(2027, 12, 31), today: date(2027, 1, 2), current: dec!(125),
            heating: dec!(10), hot_water: dec!(2), household: None, water_invoice: None, fixed, previous, complete: None,
        }
    }

    #[test]
    fn nothing_is_known_before_the_first_bill() {
        assert_eq!(estimate(&running(None, &[])), None);
    }

    #[test]
    fn a_fresh_period_expects_the_same_as_last_time() {
        let (last, fixed) = (last(), [Fixed { id: "fixed:1", share: None }]);
        let e = estimate(&running(Some(&last), &fixed)).unwrap();
        assert_eq!((e.total, e.monthly, e.verdict), (dec!(1500.00), dec!(125.00), Verdict::Fits));
    }

    #[test]
    fn heating_follows_the_season() {
        let (last, fixed) = (last(), [Fixed { id: "fixed:1", share: None }]);
        let mut r = running(Some(&last), &fixed);
        // January to March is a quarter of the year, but 45 % of the heating
        (r.today, r.heating, r.hot_water) = (date(2027, 3, 31), dec!(405), dec!(300) * dec!(90) / dec!(365));
        let e = estimate(&r).unwrap();
        assert_eq!((e.total, e.verdict), (dec!(1500.00), Verdict::Fits));
        // twice as cold
        r.heating = dec!(810);
        assert_eq!(estimate(&r).unwrap().total, dec!(2400.00));
        assert_eq!(estimate(&r).unwrap().verdict, Verdict::TooLow);
    }

    #[test]
    fn small_differences_are_fine() {
        let (last, fixed) = (last(), [Fixed { id: "fixed:1", share: None }]);
        for (current, verdict) in [(dec!(112), Verdict::TooLow), (dec!(113), Verdict::Fits), (dec!(137), Verdict::Fits), (dec!(138), Verdict::TooHigh)] {
            let mut r = running(Some(&last), &fixed);
            r.current = current;
            assert_eq!(estimate(&r).unwrap().verdict, verdict, "{current}");
        }
    }

    #[test]
    fn known_amounts_replace_the_old_ones() {
        let (last, fixed) = (last(), [Fixed { id: "fixed:1", share: Some(dec!(260)) }, Fixed { id: "fixed:new", share: None }]);
        let mut r = running(Some(&last), &fixed);
        r.water_invoice = Some(dec!(1600));
        assert_eq!(estimate(&r).unwrap().total, dec!(1860.00)); // water 600, tax 260
    }

    #[test]
    fn a_finished_period_is_exact() {
        let last = last();
        let mut r = running(None, &[]);
        (r.today, r.complete) = (date(2028, 1, 5), Some(&last));
        assert_eq!(estimate(&r).unwrap().total, dec!(1500.00));
    }
}
