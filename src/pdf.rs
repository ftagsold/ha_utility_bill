//! Bill as PDF, drawn by the embedded Typst.

use crate::calc::Figures;
use crate::compare::{Comparison, compare, sentence};
use chrono::{Datelike, Days, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use typst_as_lib::TypstEngine;

static TEMPLATE: &str = include_str!("../templates/bill.typ");
static LANDLORD_TEMPLATE: &str = include_str!("../templates/landlord.typ");
// Inter only fills in for the arrows that Roboto lacks
static FONTS: [&[u8]; 4] = [
    include_bytes!("../fonts/Roboto-Regular.ttf"),
    include_bytes!("../fonts/Roboto-Medium.ttf"),
    include_bytes!("../fonts/Roboto-Bold.ttf"),
    include_bytes!("../fonts/Inter-Regular.ttf"),
];

const DUE_DAYS: u64 = 30;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Landlord {
    pub name: String,
    pub lines: Vec<String>,
    pub iban: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tenant {
    pub name: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDownPayment {
    pub old: Decimal,
    pub new: Decimal,
    pub from: NaiveDate,
}

/// Heating kWh per calendar month, key is the first of the month.
pub type Monthly = BTreeMap<NaiveDate, Decimal>;

pub struct Bill<'a> {
    pub draft: bool,
    pub date: NaiveDate,
    pub landlord: &'a Landlord,
    pub tenant: &'a Tenant,
    pub salutation: &'a str,
    pub figures: &'a Figures,
    pub monthly: &'a Monthly,
    /// Last bill of the same tenancy. The PDF never goes back further.
    pub previous: Option<&'a (Figures, Monthly)>,
    pub down_payment: &'a NewDownPayment,
}

#[derive(Serialize)]
struct MonthPair {
    name: &'static str,
    previous: Option<Decimal>,
    current: Option<Decimal>,
}

#[derive(Serialize)]
struct Data<'a> {
    draft: bool,
    label: String,
    previous_label: String,
    date: NaiveDate,
    due: NaiveDate,
    landlord: &'a Landlord,
    tenant: &'a Tenant,
    salutation: &'a str,
    figures: &'a Figures,
    comparison: Option<&'a Comparison>,
    sentences: Vec<String>,
    months: Vec<MonthPair>,
    down_payment: &'a NewDownPayment,
}

/// "2027" for a calendar year, otherwise "03/2027 – 02/2028".
pub fn label(start: NaiveDate, end: NaiveDate) -> String {
    if (start.month(), start.day(), end.month(), end.day()) == (1, 1, 12, 31) && start.year() == end.year() {
        start.year().to_string()
    } else {
        format!("{} – {}", start.format("%m/%Y"), end.format("%m/%Y"))
    }
}

/// Every calendar month once. A period that starts mid-month touches 13 months, the two halves are added up.
fn month_pairs(f: &Figures, current: &Monthly, previous: Option<&Monthly>) -> Vec<MonthPair> {
    let of = |data: &Monthly, month: u32| {
        let values: Vec<_> = data.iter().filter(|(d, _)| d.month() == month).map(|(_, v)| *v).collect();
        (!values.is_empty()).then(|| values.iter().sum())
    };
    let first = f.input.start.with_day(1).expect("every month has a first day");
    (0..12)
        .map(|i| (first + Months::new(i)).month())
        .map(|month| MonthPair {
            name: MONTHS[month as usize - 1],
            previous: previous.and_then(|p| of(p, month)),
            current: of(current, month),
        })
        .filter(|m| m.previous.is_some() || m.current.is_some())
        .collect()
}

pub fn render(bill: &Bill) -> Result<Vec<u8>, String> {
    let f = bill.figures;
    let previous = bill.previous;
    let comparison = previous.map(|(p, _)| compare(p, f));
    let data = Data {
        draft: bill.draft,
        label: label(f.input.start, f.input.end),
        previous_label: previous.map(|(p, _)| label(p.input.start, p.input.end)).unwrap_or_default(),
        date: bill.date,
        due: bill.date + Days::new(DUE_DAYS),
        landlord: bill.landlord,
        tenant: bill.tenant,
        salutation: bill.salutation,
        figures: f,
        sentences: comparison
            .iter()
            .flat_map(|c| c.costs.iter().map(|x| sentence(x, c.per_day)))
            .collect(),
        comparison: comparison.as_ref(),
        months: month_pairs(f, bill.monthly, previous.map(|(_, m)| m)),
        down_payment: bill.down_payment,
    };
    let json = serde_json::to_vec(&data).map_err(|e| e.to_string())?;

    let engine = TypstEngine::builder()
        .fonts(FONTS)
        .with_static_source_file_resolver([("bill.typ", TEMPLATE)])
        .with_static_file_resolver([("data.json", json)])
        .build();
    let document = engine.compile("bill.typ").output.map_err(|e| e.to_string())?;
    typst_pdf::pdf(&document, &Default::default()).map_err(|e| format!("{e:?}"))
}

pub struct Report<'a> {
    pub figures: &'a Figures,
    pub monthly: &'a Monthly,
    /// Last bill of the same tenancy, for the trend.
    pub previous: Option<&'a (Figures, Monthly)>,
    /// Earlier bills of any tenancy, oldest first.
    pub history: &'a [Figures],
    /// Landlord's own electricity, when a meter for it is set up.
    pub own_kwh: Option<Decimal>,
    pub landlord: &'a Landlord,
    pub date: NaiveDate,
}

#[derive(Serialize)]
struct Year {
    label: String,
    total: Decimal,
    tenant: Decimal,
}

impl Year {
    fn of(f: &Figures) -> Self {
        Year {
            label: label(f.input.start, f.input.end),
            total: f.lines.iter().map(|l| l.total).sum(),
            tenant: f.lines.iter().map(|l| l.share).sum(),
        }
    }
}

#[derive(Serialize)]
struct LandlordData<'a> {
    label: String,
    previous_label: String,
    date: NaiveDate,
    landlord: &'a Landlord,
    figures: &'a Figures,
    previous: Option<&'a Figures>,
    months: Vec<MonthPair>,
    history: Vec<Year>,
    own_kwh: Option<Decimal>,
}

/// The landlord's own overview: KPIs, own part per line against last year, the years so far and
/// what was used. Not a bill, never sent to the tenant.
pub fn landlord_report(r: &Report) -> Result<Vec<u8>, String> {
    let f = r.figures;
    let previous = r.previous.map(|(p, _)| p);
    let data = LandlordData {
        label: label(f.input.start, f.input.end),
        previous_label: previous.map(|p| label(p.input.start, p.input.end)).unwrap_or_default(),
        date: r.date,
        landlord: r.landlord,
        figures: f,
        previous,
        months: month_pairs(f, r.monthly, r.previous.map(|(_, m)| m)),
        history: r.history.iter().chain([f]).map(Year::of).collect(),
        own_kwh: r.own_kwh,
    };
    let json = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
    let engine = TypstEngine::builder()
        .fonts(FONTS)
        .with_static_source_file_resolver([("landlord.typ", LANDLORD_TEMPLATE)])
        .with_static_file_resolver([("data.json", json)])
        .build();
    let document = engine.compile("landlord.typ").output.map_err(|e| e.to_string())?;
    typst_pdf::pdf(&document, &Default::default()).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::{calculate, tests::sample};
    use rust_decimal::dec;

    #[test]
    fn landlord_report_renders_with_and_without_history() {
        let figures = calculate(sample()).unwrap();
        let monthly: Monthly = [(NaiveDate::from_ymd_opt(2027, 3, 1).unwrap(), dec!(400)), (NaiveDate::from_ymd_opt(2027, 4, 1).unwrap(), dec!(300))].into();
        let landlord = Landlord { name: "Test".into(), ..Default::default() };
        let lone = Report { figures: &figures, monthly: &monthly, previous: None, history: &[], own_kwh: None, landlord: &landlord, date: figures.input.end };
        assert!(landlord_report(&lone).unwrap().starts_with(b"%PDF"));

        let mut input = sample();
        input.heating_pump = Some(crate::calc::Energy { kwh: dec!(200), cost: dec!(60), corrections: vec![] });
        let current = calculate(input).unwrap();
        let previous = (figures.clone(), monthly.clone());
        let full = Report {
            figures: &current, monthly: &monthly, previous: Some(&previous), history: std::slice::from_ref(&figures),
            own_kwh: Some(dec!(2100)), landlord: &landlord, date: current.input.end,
        };
        let pdf = landlord_report(&full).unwrap();
        std::fs::write(std::env::temp_dir().join("landlord_report.pdf"), &pdf).unwrap();
    }

    #[test]
    fn bill_shows_differences_of_total_meters() {
        let mut input = sample();
        input.main_water = vec![crate::calc::MainWater {
            name: "Hauptwasserzähler Keller".into(), reading: dec!(170), tenant_subs: dec!(60), total_subs: dec!(160),
            split: crate::calc::Split { tenant_units: dec!(1), total_units: dec!(2) },
        }];
        input.pump = Some(crate::calc::Energy { kwh: dec!(4500), cost: dec!(1500), corrections: vec![] });
        input.pump_split = crate::calc::Split { tenant_units: dec!(1), total_units: dec!(1) };
        let figures = calculate(input).unwrap();
        assert_eq!(figures.differences.len(), 2);
        let landlord = Landlord { name: "Test".into(), ..Default::default() };
        let tenant = Tenant { name: "Mieter".into(), lines: vec![] };
        let pdf = render(&Bill {
            draft: true, date: figures.input.end, landlord: &landlord, tenant: &tenant, salutation: "Hallo,",
            figures: &figures, monthly: &Monthly::new(), previous: None,
            down_payment: &NewDownPayment { old: dec!(130), new: dec!(120), from: figures.input.end },
        }).unwrap();
        std::fs::write(std::env::temp_dir().join("bill_differences.pdf"), &pdf).unwrap();
    }

    #[test]
    fn bill_renders_with_heating_switched_off() {
        let mut input = sample();
        input.heating = crate::calc::Energy::default();
        let figures = calculate(input).unwrap();
        let previous = (calculate(sample()).unwrap(), Monthly::new());
        let landlord = Landlord { name: "Test".into(), ..Default::default() };
        let tenant = Tenant { name: "Mieter".into(), lines: vec![] };
        let pdf = render(&Bill {
            draft: true, date: figures.input.end, landlord: &landlord, tenant: &tenant, salutation: "Hallo,",
            figures: &figures, monthly: &Monthly::new(), previous: Some(&previous),
            down_payment: &NewDownPayment { old: dec!(130), new: dec!(120), from: figures.input.end },
        });
        assert!(pdf.unwrap().starts_with(b"%PDF"));
    }
}
