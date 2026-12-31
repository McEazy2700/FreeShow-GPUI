//! One request for one place after explicit confirmation. No geolocation,
//! redirect, credential provider, configurable URL, automatic fetch or retry.
use super::model::{Forecast, LIMIT, Place};
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request, Response,
    body::{Body, Bytes},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::time::Duration;

fn request(place: Place) -> Result<Request<Empty<Bytes>>> {
    Ok(Request::get(place.url())
        .header(
            "User-Agent",
            concat!(
                "FreeShow-GPUI/",
                env!("CARGO_PKG_VERSION"),
                " https://github.com/McEazy2700/FreeShow-GPUI"
            ),
        )
        .header("Accept", "application/json, application/geo+json")
        .header("Accept-Encoding", "identity")
        .body(Empty::new())?)
}
pub(super) fn refresh(place: Place) -> Result<Forecast> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Unable to start weather request")?;
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), async {
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            let connector = hyper_rustls::HttpsConnectorBuilder::new()
                .with_provider_and_native_roots(provider)
                .context("System TLS trust unavailable")?
                .https_only()
                .enable_http1()
                .build();
            let client = Client::builder(TokioExecutor::new())
                .pool_max_idle_per_host(0)
                .retry_canceled_requests(false)
                .http1_max_buf_size(64 * 1024)
                .build::<_, Empty<Bytes>>(connector);
            let reply = client
                .request(request(place)?)
                .await
                .map_err(|_| anyhow::anyhow!("Could not connect securely to MET Norway"))?;
            let bytes = accept(reply).await?;
            Forecast::met(&bytes, Some(place), true)
        })
        .await
        .context("Weather request timed out")?
    });
    runtime.shutdown_background();
    result
}
async fn accept<B: Body<Data = Bytes> + Unpin>(reply: Response<B>) -> Result<Vec<u8>> {
    ensure!(
        reply.status() == 200,
        "MET Norway returned HTTP {}",
        reply.status().as_u16()
    );
    let headers = reply.headers();
    ensure!(
        !headers.contains_key("content-range")
            && headers
                .get("content-encoding")
                .is_none_or(|v| v == "identity"),
        "Unexpected forecast encoding"
    );
    let length = headers
        .get("content-length")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .context("Invalid forecast length")
        })
        .transpose()?;
    ensure!(length.is_none_or(|n| n <= LIMIT), "Forecast exceeds 2 MiB");
    let mut body = reply.into_body();
    let mut bytes = vec![];
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| anyhow::anyhow!("Incomplete weather response"))?;
        if let Some(data) = frame.data_ref() {
            ensure!(
                bytes.len().saturating_add(data.len()) <= LIMIT,
                "Forecast exceeds 2 MiB"
            );
            bytes.extend_from_slice(data);
        }
    }
    ensure!(
        length.is_none_or(|n| n == bytes.len()),
        "Truncated weather response"
    );
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;
    use serde_json::json;
    #[test]
    fn fixed_target_no_auth_or_imported_endpoint() {
        let place = Place::read(
            &json!({"latitude":0,"longitude":1.123456,"altitude":5,"url":"http://localhost"}),
        )
        .unwrap();
        let q = request(place).unwrap();
        assert_eq!(
            q.uri().to_string(),
            "https://api.met.no/weatherapi/locationforecast/2.0/complete?lat=0.0000&lon=1.1235&altitude=5"
        );
        assert_eq!(q.method(), "GET");
        assert!(q.headers().contains_key("user-agent"));
        assert!(!q.headers().contains_key("cookie") && !q.headers().contains_key("authorization"));
    }
    #[test]
    fn mock_responses_reject_redirects_partial_and_oversized_data() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let run = |status: u16, len: usize, n: usize| {
            rt.block_on(accept(
                Response::builder()
                    .status(status)
                    .header("Content-Length", len)
                    .body(Full::new(Bytes::from(vec![0; n])))
                    .unwrap(),
            ))
        };
        assert!(run(302, 0, 0).is_err());
        assert!(run(206, 1, 1).is_err());
        assert!(run(200, LIMIT + 1, 1).is_err());
        assert!(run(200, 0, LIMIT + 1).is_err());
        assert!(run(200, 4, 2).is_err());
        assert_eq!(run(200, 2, 2).unwrap().len(), 2);
    }
}
