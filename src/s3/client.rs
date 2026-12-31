//! A single HTTPS request per operator confirmation. No redirect, retry,
//! cookie jar, proxy discovery, credential provider chain or network logging.
use super::sign::{Credentials, Location, signed};
use anyhow::{Result, bail, ensure};
use chrono::Utc;
use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request, Response,
    body::{Body, Bytes},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(super) const LIMIT: u64 = 64 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Object {
    Current,
    Previous,
    Archive(Uuid),
}
impl Object {
    pub fn key(self) -> String {
        match self {
            Self::Current => "current.zip".into(),
            Self::Previous => "previous.zip".into(),
            Self::Archive(id) => format!("manual-backups/freeshow-{id}.zip"),
        }
    }
    pub fn upload(self) -> bool {
        matches!(self, Self::Archive(_))
    }
}

pub(super) struct Plan {
    pub location: Location,
    pub object: Object,
    pub credentials: Credentials,
}
impl Plan {
    pub fn target(&self) -> String {
        self.location.target(&self.object.key())
    }
    fn request(&self, upload: Option<Bytes>) -> Result<Request<Full<Bytes>>> {
        ensure!(
            self.object.upload() == upload.is_some(),
            "Backup operation changed"
        );
        let method = if self.object.upload() {
            Method::PUT
        } else {
            Method::GET
        };
        let body = upload.unwrap_or_default();
        ensure!(
            !self.object.upload()
                || ((4..=LIMIT).contains(&(body.len() as u64)) && body.starts_with(b"PK\x03\x04")),
            "Invalid ZIP snapshot"
        );
        let headers = signed(
            &self.location,
            &self.credentials,
            method.clone(),
            &self.location.path(&self.object.key()),
            &body,
            Utc::now(),
        )?;
        let mut request = Request::builder()
            .method(method)
            .uri(self.target())
            .body(Full::new(body))
            .map_err(|_| anyhow::anyhow!("Invalid S3 address"))?;
        *request.headers_mut() = headers;
        Ok(request)
    }
    pub fn transfer(self, upload: Option<Bytes>, stop: &AtomicBool) -> Result<Vec<u8>> {
        ensure!(!stop.load(Ordering::Acquire), "Cancelled");
        let request = self.request(upload)?;
        let sending = self.object.upload();
        drop(self);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| anyhow::anyhow!("Could not start S3 transfer"))?;
        let result = runtime.block_on(async {
            let future = async {
                // Use this build's sole Rustls provider explicitly. Ring lacks
                // hybrid post-quantum groups, but retains TLS 1.2/1.3 defaults.
                #[allow(deprecated)]
                let provider = rustls::crypto::ring::default_provider();
                let tls = hyper_rustls::HttpsConnectorBuilder::new()
                    .with_provider_and_native_roots(provider)
                    .map_err(|_| anyhow::anyhow!("No trusted TLS roots available"))?
                    .https_only()
                    .enable_http1()
                    .build();
                let client = Client::builder(TokioExecutor::new())
                    .pool_max_idle_per_host(0)
                    .retry_canceled_requests(false)
                    .http1_max_buf_size(64 * 1024)
                    .build::<_, Full<Bytes>>(tls);
                ensure!(!stop.load(Ordering::Acquire), "Cancelled");
                let reply = client.request(request).await.map_err(|_| {
                    anyhow::anyhow!("HTTPS connection failed. Check the endpoint and certificate.")
                })?;
                accept(reply, sending).await
            };
            let mut task = std::pin::pin!(future);
            let end = Instant::now() + DEADLINE;
            loop {
                ensure!(!stop.load(Ordering::Acquire), "Cancelled");
                ensure!(Instant::now() < end, "S3 transfer timed out");
                if let Ok(result) =
                    tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await
                {
                    return result;
                }
            }
        });
        runtime.shutdown_background();
        result
    }
}
async fn accept<B: Body<Data = Bytes> + Unpin>(
    reply: Response<B>,
    sending: bool,
) -> Result<Vec<u8>> {
    match reply.status().as_u16() {
        200 => {}
        201 | 204 if sending => {}
        300..=399 => bail!("S3 redirect rejected. Check the endpoint and region."),
        401 | 403 => {
            bail!("Access denied. Check permissions, region, credentials and system time.")
        }
        404 => bail!("Backup or bucket not found"),
        409 | 412 => bail!("Object already exists or conflicts. No overwrite attempted."),
        429 => bail!("Provider rate limit reached"),
        n => bail!("Unexpected S3 response (HTTP {n})"),
    }
    let headers = reply.headers();
    ensure!(
        !headers.contains_key("content-encoding") && !headers.contains_key("content-range"),
        "Unexpected encoded or partial response"
    );
    let length = headers
        .get("content-length")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| anyhow::anyhow!("Invalid S3 length"))
        })
        .transpose()?;
    let limit = if sending { 0 } else { LIMIT };
    ensure!(
        length.is_none_or(|v| v <= limit),
        "Unexpected response size or backup exceeds 64 MiB"
    );
    let mut bytes = Vec::new();
    let mut body = reply.into_body();
    while let Some(chunk) = body.frame().await {
        let frame = chunk.map_err(|_| anyhow::anyhow!("Incomplete S3 transfer"))?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        ensure!(
            bytes.len().saturating_add(data.len()) as u64 <= limit,
            "Unexpected response data or backup exceeds 64 MiB"
        );
        bytes.extend_from_slice(data);
    }
    ensure!(
        length.is_none_or(|v| v == bytes.len() as u64),
        "Incomplete S3 response"
    );
    ensure!(
        sending || bytes.starts_with(b"PK\x03\x04"),
        "Object is not a backup ZIP"
    );
    Ok(bytes)
}
#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
