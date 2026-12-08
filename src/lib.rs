pub mod api;
pub mod billing;
pub mod calc;
pub mod compare;
pub mod db;
pub mod energy;
pub mod error;
pub mod estimate;
pub mod pdf;
pub mod storage;

use chrono::{DateTime, NaiveDate, Utc};
use std::sync::Arc;

#[derive(Clone)]
pub struct App {
    pub pool: sqlx::PgPool,
    pub storage: storage::Storage,
    /// None if the model is missing, readings are then typed by hand.
    pub ocr: Option<ocr::Ocr>,
    /// One photo at a time, keeps the load of the server low.
    pub ocr_turn: Arc<tokio::sync::Semaphore>,
    /// Replaced in tests.
    pub now: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

impl App {
    pub fn today(&self) -> NaiveDate {
        (self.now)().with_timezone(&chrono_tz::Europe::Berlin).date_naive()
    }
}
pub mod ocr;
