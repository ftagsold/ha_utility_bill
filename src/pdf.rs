//! Bill as PDF, drawn by the embedded Typst.

use crate::calc::Figures;
use crate::compare::{Comparison, compare, sentence};
use chrono::{Datelike, Days, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use typst_as_lib::TypstEngine;

static TEMPLATE: &str = include_str!("../templates/bill.typ");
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
