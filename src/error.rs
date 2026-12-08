use axum::{Json, http::StatusCode, response::{IntoResponse, Response}};
use serde_json::json;

/// Message is shown to the user.
#[derive(Debug)]
pub struct Error(pub StatusCode, pub String);

pub type Result<T> = std::result::Result<T, Error>;

pub fn invalid(message: impl Into<String>) -> Error {
    Error(StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

pub fn conflict(message: impl Into<String>) -> Error {
    Error(StatusCode::CONFLICT, message.into())
}

pub fn not_found() -> Error {
    Error(StatusCode::NOT_FOUND, "Nicht gefunden.".into())
}

pub fn internal(error: impl std::fmt::Display) -> Error {
    tracing::error!("{error}");
    Error(StatusCode::INTERNAL_SERVER_ERROR, "Interner Fehler. Bitte später erneut versuchen.".into())
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::RowNotFound => not_found(),
            sqlx::Error::Database(e) if e.is_check_violation() => invalid("Ungültige Eingabe."),
            sqlx::Error::Database(e) if e.is_unique_violation() => conflict("Wurde gerade schon gespeichert. Bitte neu laden."),
            sqlx::Error::Database(e) if e.is_foreign_key_violation() => conflict("Wird noch verwendet."),
            _ => internal(error),
        }
    }
}

impl From<crate::calc::CalcError> for Error {
    fn from(error: crate::calc::CalcError) -> Self {
        conflict(error.to_string())
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
