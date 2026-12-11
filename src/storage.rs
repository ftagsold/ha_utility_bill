//! Photos and bills on a WebDAV server.

use reqwest::{Client, Method, StatusCode, Url, header};
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Clone)]
pub struct Storage {
    client: Client,
    base: Url,
    username: String,
    token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Die Datei fehlt im Cloud-Speicher.")]
    Missing,
    #[error("Die Datei im Cloud-Speicher wurde verändert.")]
    Changed,
    #[error("Der Cloud-Speicher ist gerade nicht erreichbar. Bitte später erneut versuchen.")]
    Unavailable,
}

impl From<StorageError> for crate::error::Error {
    fn from(error: StorageError) -> Self {
        let status = match error {
            StorageError::Unavailable => axum::http::StatusCode::BAD_GATEWAY,
            _ => axum::http::StatusCode::NOT_FOUND,
        };
        Self(status, error.to_string())
    }
}

/// Details go to the log, without credentials: reqwest never prints headers.
fn unavailable(error: impl std::fmt::Display) -> StorageError {
    tracing::error!("webdav: {error}");
    StorageError::Unavailable
}

pub fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Text that is safe as a file name.
pub fn file_name(text: &str) -> String {
    let name: String = text.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    if name.is_empty() { "_".into() } else { name.chars().take(60).collect() }
}

impl Storage {
    pub fn new(base: &str, username: String, token: String) -> Result<Self, String> {
        let base = Url::parse(base).map_err(|_| "WEBDAV_URL is not a valid url")?;
        if base.cannot_be_a_base() || !base.username().is_empty() || base.password().is_some() {
            return Err("WEBDAV_URL must be a plain url, credentials belong into WEBDAV_USERNAME and WEBDAV_TOKEN".into());
        }
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            // never send credentials elsewhere
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client, base, username, token })
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut().expect("checked in new").pop_if_empty().extend(path.split('/'));
        url
    }

    fn request(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        self.client.request(method, url).basic_auth(&self.username, Some(&self.token))
    }

    /// Creates missing folders, never overwrites.
    pub async fn put(&self, path: &str, mime: &str, data: Vec<u8>) -> Result<(), StorageError> {
        let mkcol = Method::from_bytes(b"MKCOL").expect("valid method");
        for (i, _) in path.match_indices('/') {
            let status = self
                .request(mkcol.clone(), self.url(&path[..i]))
                .send()
                .await
                .map_err(unavailable)?
                .status();
            // 405: exists already
            if !status.is_success() && status != StatusCode::METHOD_NOT_ALLOWED {
                return Err(unavailable(format!("creating a folder returned {status}")));
            }
        }
        let status = self
            .request(Method::PUT, self.url(path))
            .header(header::IF_NONE_MATCH, "*")
            .header(header::CONTENT_TYPE, mime)
            .body(data)
            .send()
            .await
            .map_err(unavailable)?
            .status();
        if !status.is_success() {
            return Err(unavailable(format!("upload returned {status}")));
        }
        Ok(())
    }

    pub async fn get(&self, path: &str, hash: &str) -> Result<Vec<u8>, StorageError> {
        let response = self.request(Method::GET, self.url(path)).send().await.map_err(unavailable)?;
        match response.status() {
            StatusCode::NOT_FOUND => return Err(StorageError::Missing),
            status if !status.is_success() => return Err(unavailable(format!("download returned {status}"))),
            _ => {}
        }
        let data = response.bytes().await.map_err(unavailable)?.to_vec();
        if sha256(&data) != hash {
            return Err(StorageError::Changed);
        }
        Ok(data)
    }

    /// Removes a file. A missing file counts as done.
    pub async fn delete(&self, path: &str) -> Result<(), StorageError> {
        let status = self.request(Method::DELETE, self.url(path)).send().await.map_err(unavailable)?.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(unavailable(format!("delete returned {status}")))
        }
    }

    /// Uploads to a fresh path, replacing anything there (used for the reset archive).
    pub async fn put_overwrite(&self, path: &str, mime: &str, data: Vec<u8>) -> Result<(), StorageError> {
        self.delete(path).await.ok();
        self.put(path, mime, data).await
    }
}
