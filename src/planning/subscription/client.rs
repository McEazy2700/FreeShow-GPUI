//! Explicit HTTPS only. Deliberately keep the address out of Debug,
//! GPUI element IDs, logs, status strings, event metadata and disk state.
use super::{Event, ical};
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request, Response,
    body::{Body, Bytes},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(super) const MAX_LINK: usize = 8192;
const LIMIT: usize = 8 * 1024 * 1024;
pub(super) struct Link {
    target: Zeroizing<String>,
    pub host: String,
}
impl Link {
    pub fn parse(input: &str) -> Result<Self> {
        let raw = input.trim();
        ensure!(
            raw.len() <= MAX_LINK
                && !raw
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || c == '\\'),
            "Use a valid calendar link with no spaces"
        );
        let (scheme, tail) = raw
            .split_once("://")
            .context("Enter a full https:// or webcal:// calendar link")?;
        ensure!(
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("webcal"),
            "Only HTTPS or webcal calendar links are accepted"
        );
        let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
        ensure!(
            !authority.is_empty() && !authority.contains(['@', '%']) && !tail.contains('#'),
            "Credentials and fragments are not accepted in feed links"
        );
        let secure = Zeroizing::new(format!("https://{tail}"));
        let parsed =
            url::Url::parse(&secure).map_err(|_| anyhow::anyhow!("Invalid calendar address"))?;
        ensure!(
            parsed.scheme() == "https"
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.host().is_some()
                && parsed.port() != Some(0),
            "Invalid HTTPS calendar host"
        );
        let host = parsed[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
        ensure!(host.len() <= 260, "Calendar host is too long");
        let target = Zeroizing::new(String::from(parsed));
        ensure!(
            target.len() <= MAX_LINK,
            "Calendar address exceeds 8192 bytes"
        );
        Ok(Self { host, target })
    }
    pub fn same(&self, b: &Self) -> bool {
        self.target == b.target
    }
    fn request(&self) -> Result<Request<Empty<Bytes>>> {
        Request::get(self.target.as_str())
            .header(
                "User-Agent",
                concat!("FreeShow-GPUI/", env!("CARGO_PKG_VERSION")),
            )
            .header("Accept", "text/calendar, application/octet-stream;q=0.5")
            .header("Accept-Encoding", "identity")
            .body(Empty::new())
            .map_err(|_| anyhow::anyhow!("Invalid HTTPS calendar request"))
    }
}

pub(super) fn download(link: &Link, cancel: &AtomicBool) -> Result<Vec<Event>> {
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    let request = link.request()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| anyhow::anyhow!("Could not start calendar transfer"))?;
    let result = runtime.block_on(async {
        let transfer = async {
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            let connector = hyper_rustls::HttpsConnectorBuilder::new()
                .with_provider_and_native_roots(provider)
                .map_err(|_| anyhow::anyhow!("System TLS trust unavailable"))?
                .https_only()
                .enable_http1()
                .build();
            let client = Client::builder(TokioExecutor::new())
                .pool_max_idle_per_host(0)
                .retry_canceled_requests(false)
                .http1_max_buf_size(64 * 1024)
                .build::<_, Empty<Bytes>>(connector);
            ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
            let response = client.request(request).await.map_err(|_| {
                anyhow::anyhow!(
                    "Secure calendar connection failed. Check the link and server certificate."
                )
            })?;
            accept(response).await
        };
        let mut task = std::pin::pin!(transfer);
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
            ensure!(Instant::now() < end, "Calendar download timed out");
            if let Ok(value) = tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await
            {
                return value;
            }
        }
    });
    runtime.shutdown_background();
    let bytes = result?;
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    decode(&bytes)
}
pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Event>> {
    // A provider can echo the signed URL in an HTML error page or an
    // invalid ICS property. Keep all server-supplied parser errors private.
    ical::decode(bytes).map_err(|_| {
        anyhow::anyhow!(
            "Invalid or unsupported iCalendar data, or no active events. Nothing imported."
        )
    })
}
async fn accept<B: Body<Data = Bytes> + Unpin>(
    response: Response<B>,
) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        !response.status().is_redirection(),
        "Calendar redirects are blocked. Enter the final HTTPS feed address."
    );
    ensure!(
        response.status() == 200,
        "Calendar provider returned HTTP {}",
        response.status().as_u16()
    );
    let headers = response.headers();
    ensure!(
        !headers.contains_key("content-range")
            && headers
                .get("content-encoding")
                .is_none_or(|v| v == "identity"),
        "Partial or compressed calendar responses are unsupported"
    );
    let length = headers
        .get("content-length")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .context("Invalid response length")
        })
        .transpose()?;
    ensure!(length.is_none_or(|n| n <= LIMIT), "Calendar exceeds 8 MiB");
    let mut body = response.into_body();
    let mut data = Zeroizing::new(Vec::new());
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| anyhow::anyhow!("Calendar download interrupted"))?;
        if let Some(chunk) = frame.data_ref() {
            ensure!(
                data.len().saturating_add(chunk.len()) <= LIMIT,
                "Calendar exceeds 8 MiB"
            );
            data.extend_from_slice(chunk);
        }
    }
    ensure!(
        length.is_none_or(|n| n == data.len()),
        "Incomplete calendar download"
    );
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;
    #[test]
    fn verified_https_preserves_signed_paths_but_never_displays_them() {
        let link = Link::parse(
            " Webcal://Calendar.Example:444/deep%20path/secret.ics?credential=secret%2Fabc ",
        )
        .unwrap();
        assert_eq!(link.host, "calendar.example:444");
        let req = link.request().unwrap();
        assert_eq!(
            req.uri().to_string(),
            "https://calendar.example:444/deep%20path/secret.ics?credential=secret%2Fabc"
        );
        assert!(link.same(&Link::parse(&req.uri().to_string()).unwrap()));
        assert!(
            req.headers().get("authorization").is_none()
                && req.headers().get("cookie").is_none()
                && req.headers().get("referer").is_none()
        );
        assert_eq!(req.method(), "GET");
    }
    #[test]
    fn reject_credentials_unsafe_schemes_and_host_confusion_without_echoing_secrets() {
        for input in [
            "https://user:secret@host.example/a",
            "webcal://@host.example/secret",
            "file:///secret",
            "host.example/secret",
            "http://host.example/secret",
            "https:///secret",
            "https://host.example\\@secret",
            "webcal://%73ecret.com/abc",
            "https://host.example:100000/secret",
            "https://host.example/secret#fragment",
            "https://host.example/a\r\nsecret",
        ] {
            let msg = Link::parse(input).err().unwrap().to_string();
            assert!(!msg.contains("secret"));
        }
        let link = Link::parse("https://host.example/secret").unwrap();
        assert!(download(&link, &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn simulated_redirects_and_bad_responses_never_echo_private_material() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let run = |code: u16, length: usize, n: usize| {
            rt.block_on(accept(
                Response::builder()
                    .status(code)
                    .header("location", "http://example.com/secret")
                    .header("content-length", length)
                    .body(Full::new(Bytes::from(vec![0; n])))
                    .unwrap(),
            ))
        };
        for (code, len, n) in [
            (301, 0, 0),
            (307, 0, 0),
            (401, 0, 0),
            (206, 0, 0),
            (200, LIMIT + 1, 0),
            (200, 0, LIMIT + 1),
            (200, 5, 1),
        ] {
            let msg = run(code, len, n).unwrap_err().to_string();
            assert!(!msg.contains("secret"));
        }
        assert_eq!(run(200, 3, 3).unwrap().len(), 3);
        assert!(
            !decode(b"BEGIN:VCALENDAR\nsecret\nEND:VCALENDAR")
                .unwrap_err()
                .to_string()
                .contains("secret")
        );
    }
}
