pub mod api;
pub mod billing;
pub mod calc;
pub mod compare;
pub mod danger;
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
    /// Progress of a running system reset, polled by the panel.
    pub reset: Arc<tokio::sync::Mutex<Progress>>,
    /// Replaced in tests.
    pub now: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

/// State of the system-reset worker.
#[derive(Clone, Default, serde::Serialize)]
pub struct Progress {
    pub running: bool,
    pub phase: String,
    pub done: u32,
    pub total: u32,
    pub done_at_least_once: bool,
    pub error: Option<String>,
}

impl App {
    pub fn today(&self) -> NaiveDate {
        (self.now)().with_timezone(&chrono_tz::Europe::Berlin).date_naive()
    }
}
pub mod ocr;
