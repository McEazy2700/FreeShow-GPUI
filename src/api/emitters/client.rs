//! Send exactly one approved operator-entered request. No redirects, retry,
//! proxy configuration, cookies, environment credentials or response bodies.
use super::request::Signal;
use anyhow::{Result, ensure};
use http_body_util::Full;
use hyper::{Request, body::Bytes};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::time::Duration;

pub(super) fn send(signal: Signal) -> Result<u16> {
    let mut request = Request::builder()
        .uri(signal.url.as_str())
        .method(signal.method.as_str());
    if !signal.mime.is_empty() {
        request = request.header("Content-Type", &signal.mime);
    }
    let request = request.body(Full::new(Bytes::from(signal.body)))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async move {
        #[allow(deprecated)]
        let tls = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_native_roots(rustls::crypto::ring::default_provider())?
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .retry_canceled_requests(false)
            .http1_max_buf_size(32768)
            .build::<_, Full<Bytes>>(tls);
        let response =
            tokio::time::timeout(Duration::from_secs(5), client.request(request)).await??;
        let status = response.status();
        ensure!(status.is_success(), "Peer declined command");
        Ok(status.as_u16())
    });
    runtime.shutdown_background();
    result
}
