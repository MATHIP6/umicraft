// SPDX-License-Identifier: MIT OR Apache-2.0

//! The network seam of the updater.
//!
//! A [`Transport`] only streams a response body; every check that protects the
//! install (size limits, SHA-256, the `.part` file, signatures) lives in the
//! launcher code above it, so the tests drive that code through an in-memory
//! transport and [`HttpTransport`] stays a thin adapter over reqwest.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::error::{LauncherError, LauncherResult};

/// Receives a response body chunk by chunk; an error stops the download.
pub type BodySink<'a> = dyn FnMut(&[u8]) -> LauncherResult<()> + Send + 'a;

/// Something that can `GET` a URL.
pub trait Transport: Send + Sync {
    /// Requests `url` and feeds the body to `sink` as it arrives.
    ///
    /// # Errors
    ///
    /// A transport error ([`LauncherError::Http`], [`LauncherError::HttpStatus`])
    /// or the first error returned by `sink`.
    fn get<'a>(
        &'a self,
        url: &'a str,
        sink: &'a mut BodySink<'_>,
    ) -> impl Future<Output = LauncherResult<()>> + Send + 'a;
}

/// A shared transport: the caller can keep a handle on the one the updater uses.
impl<T: Transport> Transport for Arc<T> {
    fn get<'a>(
        &'a self,
        url: &'a str,
        sink: &'a mut BodySink<'_>,
    ) -> impl Future<Output = LauncherResult<()>> + Send + 'a {
        T::get(self, url, sink)
    }
}

/// The real transport: HTTPS through reqwest with rustls.
#[derive(Debug, Clone)]
pub struct HttpTransport {
    client: reqwest::Client,
}

impl HttpTransport {
    /// Builds the client.
    ///
    /// There is no total timeout, because a client archive on a slow link can
    /// take minutes; a stalled connection is caught by the read timeout instead.
    ///
    /// # Errors
    ///
    /// [`LauncherError::Http`] when the TLS backend cannot be set up.
    pub fn new() -> LauncherResult<Self> {
        reqwest::Client::builder()
            .user_agent(concat!("umicraft-launcher/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .https_only(true)
            .build()
            .map(|client| Self { client })
            .map_err(|source| LauncherError::Http {
                url: String::new(),
                source,
            })
    }
}

impl Transport for HttpTransport {
    async fn get<'a>(&'a self, url: &'a str, sink: &'a mut BodySink<'_>) -> LauncherResult<()> {
        let http_error = |source| LauncherError::Http {
            url: url.to_owned(),
            source,
        };
        let mut response = self.client.get(url).send().await.map_err(http_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(LauncherError::HttpStatus {
                url: url.to_owned(),
                status: status.as_u16(),
            });
        }
        while let Some(chunk) = response.chunk().await.map_err(http_error)? {
            sink(&chunk)?;
        }
        Ok(())
    }
}

/// Downloads `url` into memory, stopping as soon as the body passes `limit` bytes.
///
/// # Errors
///
/// The transport's errors and [`LauncherError::TooLarge`].
pub async fn fetch_limited<T: Transport>(
    transport: &T,
    url: &str,
    limit: u64,
) -> LauncherResult<Vec<u8>> {
    let mut body = Vec::new();
    let mut sink = |chunk: &[u8]| {
        if (body.len() + chunk.len()) as u64 > limit {
            return Err(LauncherError::TooLarge {
                url: url.to_owned(),
                limit,
            });
        }
        body.extend_from_slice(chunk);
        Ok(())
    };
    transport.get(url, &mut sink).await?;
    Ok(body)
}
