//! One router per role. The socket decides which one is used.

mod landlord;
mod readings;
mod state;

use crate::{App, db, error::{Error, Result, not_found}};
use axum::{
    Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::{get, post},
};
use std::sync::LazyLock;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Landlord,
    Tenant,
}

#[derive(Clone)]
pub struct Context {
    pub app: App,
    pub role: Role,
}

/// Name of the Home Assistant user, set by the proxy.
pub struct User(pub String);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let name = parts.headers.get("x-user").and_then(|v| v.to_str().ok()).unwrap_or("");
        let name = percent_encoding::percent_decode_str(name).decode_utf8_lossy();
        Ok(Self(if name.is_empty() { "unbekannt".into() } else { name.chars().take(100).collect() }))
    }
}

pub fn router(app: App, role: Role) -> Router {
    let mut router = Router::new()
        .route("/panel.js", get(panel))
        .route("/state", get(state::get))
        .route("/readings", post(readings::add))
        .route("/ocr", post(readings::ocr))
        .route("/files/{id}", get(file))
        .route("/bills/{id}/pdf", get(bill_pdf))
        .route("/bills/{id}/landlord", get(bill_landlord));
    if role == Role::Landlord {
        router = router.merge(landlord::router());
    }
    router.layer(DefaultBodyLimit::max(16 * 1024 * 1024)).with_state(Context { app, role })
}

/// Built by panel/, so panel and service always match.
static PANEL: &str = include_str!("../../panel/dist/panel.js");

async fn panel(headers: HeaderMap) -> impl IntoResponse {
    static TAG: LazyLock<String> = LazyLock::new(|| format!("\"{}\"", &crate::storage::sha256(PANEL.as_bytes())[..16]));
    // checked on every load, an update of the container shows at once
    let caching = [(header::ETAG, TAG.as_str()), (header::CACHE_CONTROL, "no-cache")];
    if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v.as_bytes() == TAG.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, caching).into_response();
    }
    (caching, [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PANEL).into_response()
}

fn download(mime: &str, name: &str, data: Vec<u8>) -> impl IntoResponse + use<> {
    let mut headers = HeaderMap::new();
    let mut set = |key, value: &str| {
        if let Ok(value) = value.parse() {
            headers.insert(key, value);
        }
    };
    set(header::CONTENT_TYPE, mime);
    set(header::CONTENT_DISPOSITION, &format!("inline; filename=\"{name}\""));
    set(header::CACHE_CONTROL, "private, no-store");
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    (headers, data)
}

/// Returns the mime, the name the browser should save it under, and the bytes.
/// The saved name is the stored path's last segment, so it carries the date prefix.
async fn load(c: &Context, id: Uuid) -> Result<(String, String, Vec<u8>)> {
    let mut db = c.app.pool.acquire().await?;
    let (path, hash, mime, party, tenancy): (String, String, String, String, Option<i32>) =
        sqlx::query_as("select path, sha256, mime, party, tenancy_id from file where id = $1")
            .bind(id)
            .fetch_optional(&mut *db).await?
            .ok_or_else(not_found)?;
    if c.role == Role::Tenant {
        let current = db::tenancy(&mut db).await?.map(|t| t.id);
        if party != "tenant" || current.is_none() || tenancy != current {
            return Err(not_found());
        }
    }
    drop(db);
    let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
    Ok((mime, name, c.app.storage.get(&path, &hash).await?))
}

async fn file(State(c): State<Context>, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let (mime, name, data) = load(&c, id).await?;
    Ok(download(&mime, &name, data))
}

async fn bill_pdf(State(c): State<Context>, Path(id): Path<i32>) -> Result<impl IntoResponse> {
    let file: Uuid = sqlx::query_scalar("select file_id from bill where id = $1")
        .bind(id)
        .fetch_optional(&c.app.pool).await?
        .ok_or_else(not_found)?;
    let (mime, name, data) = load(&c, file).await?;
    Ok(download(&mime, &name, data))
}

async fn bill_landlord(State(c): State<Context>, Path(id): Path<i32>) -> Result<impl IntoResponse> {
    if c.role != Role::Landlord {
        return Err(not_found());
    }
    let row: Option<(Option<Uuid>, i32)> =
        sqlx::query_as("select landlord_file_id, tenancy_id from bill where id = $1")
            .bind(id).fetch_optional(&c.app.pool).await?;
    let (file, tenancy_id) = row.ok_or_else(not_found)?;
    // a copy was stored at billing time → serve it; otherwise render one now from the snapshot
    if let Some(file) = file {
        let (mime, name, data) = load(&c, file).await?;
        return Ok(download(&mime, &name, data));
    }
    let row: (sqlx::types::Json<crate::calc::Figures>, sqlx::types::Json<crate::pdf::Monthly>) =
        sqlx::query_as("select figures, monthly from bill where id = $1").bind(id).fetch_one(&c.app.pool).await?;
    let (figures, monthly) = (row.0.0, row.1.0);
    let name = format!("{}_Vermieter.pdf", crate::pdf::label(figures.input.start, figures.input.end).replace('/', "-"));
    let mut db = c.app.pool.acquire().await?;
    let pdf = crate::billing::landlord_report(&mut db, figures, monthly, tenancy_id, Some(id), None, c.app.today()).await?;
    Ok(download("application/pdf", &name, pdf))
}
