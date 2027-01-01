//! A reviewed, session-only HTTPS source. Hyper performs exactly one GET.
//! No OS media engine sees the URL or receives any intermediary metadata.
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request, Response,
    body::{Body, Bytes},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(super) const LIMIT: usize = 8192;
pub(super) struct Link {
    target: Zeroizing<String>,
    pub host: String,
}
impl Link {
    pub fn parse(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        ensure!(
            raw.len() <= LIMIT
                && !raw
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '#')),
            "Use an HTTPS stream address without spaces or fragments"
        );
        let (scheme, tail) = raw.split_once("://").context("Use an HTTPS address")?;
        let authority = tail.split(['/', '?']).next().unwrap_or_default();
        ensure!(
            scheme.eq_ignore_ascii_case("https")
                && !authority.is_empty()
                && !authority.contains(['@', '%']),
            "Credentials and non-HTTPS links are unsupported"
        );
        let parsed = url::Url::parse(raw).map_err(|_| anyhow::anyhow!("Invalid HTTPS address"))?;
        let Some(url::Host::Domain(domain)) = parsed.host() else {
            anyhow::bail!("Use the stream's public HTTPS hostname")
        };
        ensure!(
            domain.contains('.')
                && !domain.ends_with('.')
                && !domain.ends_with(".localhost")
                && !domain.ends_with(".local")
                && parsed.port() != Some(0)
                && parsed.username().is_empty()
                && parsed.password().is_none(),
            "Use a public HTTPS hostname"
        );
        let host = parsed[url::Position::BeforeHost..url::Position::AfterPort].to_string();
        let target = Zeroizing::new(String::from(parsed));
        ensure!(
            target.len() <= LIMIT && host.len() <= 260,
            "Address too long"
        );
        Ok(Self { target, host })
    }
    pub fn same(&self, other: &Self) -> bool {
        self.target.as_str() == other.target.as_str()
    }
    fn request(&self) -> Result<Request<Empty<Bytes>>> {
        Request::get(self.target.as_str())
            .header(
                "User-Agent",
                concat!("FreeShow-GPUI/", env!("CARGO_PKG_VERSION")),
            )
            .header("Accept", "audio/mpeg, audio/mp3")
            .header("Accept-Encoding", "identity")
            .header("Icy-MetaData", "0")
            .body(Empty::new())
            .map_err(|_| anyhow::anyhow!("Invalid stream request"))
    }
    pub fn play(&self, out: &mut freeshow_media::AudioStream) -> Result<()> {
        ensure!(!out.cancelled(), "Stream stopped");
        let request = self.request()?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("Cannot start stream worker")?;
        let result = rt.block_on(async {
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
            let response = wait(client.request(request), out).await?.map_err(|_| {
                anyhow::anyhow!(
                    "Secure stream connection failed. Check the address and certificate."
                )
            })?;
            receive(response, out).await
        });
        rt.shutdown_background();
        result
    }
}
trait Output {
    fn send(&mut self, bytes: &[u8]) -> Result<()>;
    fn stopped(&self) -> bool;
    fn ready(&self) -> bool;
}
impl Output for freeshow_media::AudioStream {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.write(bytes)
    }
    fn stopped(&self) -> bool {
        self.cancelled()
    }
    fn ready(&self) -> bool {
        self.received_audio()
    }
}
async fn wait<F: std::future::Future>(future: F, out: &impl Output) -> Result<F::Output> {
    let mut task = std::pin::pin!(future);
    let start = Instant::now();
    loop {
        ensure!(!out.stopped(), "Stream stopped");
        ensure!(
            start.elapsed() < Duration::from_secs(15),
            "Stream connection timed out"
        );
        if let Ok(result) = tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await {
            return Ok(result);
        }
    }
}

// Strip interleaved ICY metadata even when the sender ignores Icy-MetaData: 0.
struct Icy {
    interval: usize,
    remaining: usize,
    skip: usize,
}
impl Icy {
    fn new(interval: usize) -> Result<Self> {
        ensure!(
            (64..=1_048_576).contains(&interval),
            "Invalid metadata interval"
        );
        Ok(Self {
            interval,
            remaining: interval,
            skip: 0,
        })
    }
    fn push(&mut self, mut bytes: &[u8], out: &mut impl Output) -> Result<()> {
        while !bytes.is_empty() {
            if self.skip > 0 {
                let size = self.skip.min(bytes.len());
                self.skip -= size;
                bytes = &bytes[size..];
            } else if self.remaining == 0 {
                self.skip = usize::from(bytes[0]) * 16;
                self.remaining = self.interval;
                bytes = &bytes[1..];
            } else {
                let size = self.remaining.min(bytes.len());
                out.send(&bytes[..size])?;
                self.remaining -= size;
                bytes = &bytes[size..];
            }
        }
        Ok(())
    }
}

async fn receive<B: Body<Data = Bytes> + Unpin>(
    response: Response<B>,
    out: &mut impl Output,
) -> Result<()> {
    ensure!(
        !response.status().is_redirection(),
        "Redirect blocked. Enter the final HTTPS stream address."
    );
    ensure!(
        response.status() == 200,
        "Audio provider returned HTTP {}",
        response.status().as_u16()
    );
    let h = response.headers();
    ensure!(
        !h.contains_key("content-range")
            && h.get("content-encoding").is_none_or(|v| v == "identity"),
        "Compressed or partial responses are unsupported"
    );
    let mime = h
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    ensure!(
        matches!(
            mime.as_str(),
            "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mp3"
        ),
        "Use a direct MP3 audio stream. Playlists and web pages are unsupported."
    );
    let mut icy = h
        .get("icy-metaint")
        .map(|v| {
            let n = v
                .to_str()
                .ok()
                .and_then(|s| s.parse().ok())
                .context("Invalid metadata interval")?;
            Icy::new(n)
        })
        .transpose()?;
    let mut body = response.into_body();
    let start = Instant::now();
    let mut total = 0u64;
    while let Some(part) = wait(body.frame(), out).await? {
        let frame = part.map_err(|_| anyhow::anyhow!("Audio connection interrupted"))?;
        ensure!(
            start.elapsed() < Duration::from_secs(12 * 3600),
            "Twelve-hour stream limit reached"
        );
        ensure!(
            out.ready() || start.elapsed() < Duration::from_secs(20),
            "No playable audio received"
        );
        let Ok(bytes) = frame.into_data() else {
            continue;
        };
        total = total.saturating_add(bytes.len() as u64);
        ensure!(
            total <= 2 * 1024 * 1024 * 1024,
            "Two GiB stream limit reached"
        );
        if let Some(icy) = &mut icy {
            icy.push(&bytes, out)?;
        } else {
            out.send(&bytes)?;
        }
    }
    ensure!(out.ready(), "No MP3 audio received");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Icy, Link, Output, receive};
    use anyhow::Result;
    use http_body_util::{Empty, Full};
    use hyper::{Response, body::Bytes};
    use std::{
        io::{Read, Write},
        net::TcpListener,
        time::Duration,
    };
    #[derive(Default)]
    struct Collector(Vec<u8>);
    impl Output for Collector {
        fn send(&mut self, data: &[u8]) -> Result<()> {
            self.0.extend_from_slice(data);
            Ok(())
        }
        fn stopped(&self) -> bool {
            false
        }
        fn ready(&self) -> bool {
            !self.0.is_empty()
        }
    }
    fn silence() -> Vec<u8> {
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        frame
    }
    #[test]
    fn credentials_fragments_numeric_hosts_and_plaintext_are_rejected_without_network() {
        for invalid in [
            "file:///var/private",
            "http://example.invalid/a",
            "https://../a",
            "https://127.0.0.1",
            "https://[::1]",
            "https://127.1/",
            "https://localhost",
            "https://host.local/",
            "https://localhost:443/",
            "https://name@host.example.invalid",
            "https://user:secret@host.example.invalid",
            "https://host.example.invalid/path#secret",
            "https://host.example.invalid:0",
            "https://host.example.invalid/a b",
            "https://host.example.invalid\\other",
        ] {
            assert!(Link::parse(invalid).is_err(), "{invalid}");
        }
        let link = Link::parse("https://audio.example.invalid:8443/private?key=hidden").unwrap();
        assert_eq!(link.host, "audio.example.invalid:8443");
        let req = link.request().unwrap();
        assert_eq!(req.method(), "GET");
        assert_eq!(req.headers()["icy-metadata"], "0");
        assert!(!req.headers().contains_key("authorization"));
    }
    #[test]
    fn private_metadata_is_removed_even_across_byte_boundaries() {
        let frame = silence();
        let mut wire = frame.clone();
        wire.push(1);
        wire.extend([42; 16]);
        wire.extend(&frame);
        wire.push(0);
        for size in [1, 3, 18, 417, 8192] {
            let mut icy = Icy::new(417).unwrap();
            let mut out = Collector::default();
            for chunk in wire.chunks(size) {
                icy.push(chunk, &mut out).unwrap();
            }
            assert_eq!(out.0, frame.repeat(2));
        }
    }
    #[test]
    fn redirects_playlists_partial_responses_and_errors_never_reach_the_decoder() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for (status, mime, extra, value) in [
            (
                302,
                "audio/mpeg",
                "Location",
                "https://invalid.invalid/private",
            ),
            (206, "audio/mpeg", "Content-Range", "bytes 0-6/7"),
            (200, "audio/mpeg", "Content-Encoding", "gzip"),
            (200, "audio/mpeg", "Icy-MetaInt", "0"),
            (200, "audio/x-mpegurl", "test", "playlist"),
            (200, "text/html", "test", "private"),
            (403, "audio/mpeg", "test", "private"),
        ] {
            let response = Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .header(extra, value)
                .body(Full::new(Bytes::from_static(b"private")))
                .unwrap();
            let mut out = Collector::default();
            let err = runtime.block_on(receive(response, &mut out)).unwrap_err();
            assert!(!err.to_string().contains("private"));
            assert!(out.0.is_empty());
        }
    }
    #[test]
    fn synthetic_loopback_audio_reads_only_the_reviewed_response() {
        // The plain HTTP connector exists only in this test and points
        // directly at our random local port. No DNS or public service.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut raw = Vec::new();
            while !raw.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                stream.read_exact(&mut b).unwrap();
                raw.push(b[0]);
                assert!(raw.len() < 1024);
            }
            assert!(raw.starts_with(b"GET /live HTTP/1.1\r\n"));
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 834\r\nConnection: close\r\n\r\n").unwrap();
            for chunk in silence().repeat(2).chunks(31) {
                stream.write_all(chunk).unwrap();
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut out = Collector::default();
        rt.block_on(async {
            let client =
                hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
                    .build_http::<Empty<Bytes>>();
            let response = client
                .get(format!("http://127.0.0.1:{port}/live").parse().unwrap())
                .await
                .unwrap();
            receive(response, &mut out).await.unwrap();
        });
        server.join().unwrap();
        assert_eq!(out.0, silence().repeat(2));
    }
}
