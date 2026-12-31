//! Explicit HTTPS only. Deliberately keep the address out of Debug,
//! GPUI element IDs, logs, status strings, slide metadata and disk state.
use anyhow::{Context, Result, ensure};
use http_body_util::{BodyExt, Empty};
use hyper::{
    Request, Response,
    body::{Body, Bytes},
};
use hyper_util::{client::legacy::Client, rt::TokioExecutor};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const MAX_LINK: usize = 8192;
const TEXT_LIMIT: usize = 64 * 1024;
const XML_LIMIT: usize = 2 * 1024 * 1024;
const ROWS: usize = 4096;

#[derive(Clone)]
pub(super) enum Input {
    File(PathBuf),
    Text(Link),
    Rss(Link),
}
#[derive(Clone)]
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
            "Use a valid feed link with no spaces"
        );
        let (scheme, tail) = raw
            .split_once("://")
            .context("Enter a full https:// feed link")?;
        ensure!(
            scheme.eq_ignore_ascii_case("https"),
            "Only HTTPS feed links are accepted"
        );
        let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
        ensure!(
            !authority.is_empty() && !authority.contains(['@', '%']) && !tail.contains('#'),
            "Credentials and fragments are not accepted in feed links"
        );
        let secure = Zeroizing::new(format!("https://{tail}"));
        let parsed =
            url::Url::parse(&secure).map_err(|_| anyhow::anyhow!("Invalid feed address"))?;
        ensure!(
            parsed.scheme() == "https"
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.host().is_some()
                && parsed.port() != Some(0),
            "Invalid HTTPS feed host"
        );
        let host = parsed[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
        ensure!(host.len() <= 260, "Feed host is too long");
        let target = Zeroizing::new(String::from(parsed));
        ensure!(target.len() <= MAX_LINK, "Feed address exceeds 8192 bytes");
        Ok(Self { host, target })
    }
    fn request(&self, rss: bool) -> Result<Request<Empty<Bytes>>> {
        Request::get(self.target.as_str())
            .header(
                "User-Agent",
                concat!("FreeShow-GPUI/", env!("CARGO_PKG_VERSION")),
            )
            .header(
                "Accept",
                if rss {
                    "application/rss+xml, application/atom+xml, application/xml, text/xml"
                } else {
                    "text/plain, application/octet-stream;q=0.5"
                },
            )
            .header("Accept-Encoding", "identity")
            .body(Empty::new())
            .map_err(|_| anyhow::anyhow!("Invalid HTTPS feed request"))
    }
}

fn download(link: &Link, rss: bool, cancel: &AtomicBool) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    let request = link.request(rss)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| anyhow::anyhow!("Could not start feed transfer"))?;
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
                    "Secure feed connection failed. Check the link and server certificate."
                )
            })?;
            accept(response, if rss { XML_LIMIT } else { TEXT_LIMIT }).await
        };
        let mut task = std::pin::pin!(transfer);
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
            ensure!(Instant::now() < end, "Feed download timed out");
            if let Ok(value) = tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await
            {
                return value;
            }
        }
    });
    runtime.shutdown_background();
    result
}
async fn accept<B: Body<Data = Bytes> + Unpin>(
    response: Response<B>,
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        !response.status().is_redirection(),
        "Feed redirects are blocked. Enter the final HTTPS feed address."
    );
    ensure!(
        response.status() == 200,
        "Feed provider returned HTTP {}",
        response.status().as_u16()
    );
    let headers = response.headers();
    ensure!(
        !headers.contains_key("content-range")
            && headers
                .get("content-encoding")
                .is_none_or(|v| v == "identity"),
        "Partial or compressed feed responses are unsupported"
    );
    if let Some(mime) = headers.get("content-type") {
        let media = mime
            .to_str()
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        ensure!(
            !media.eq_ignore_ascii_case("text/html")
                && !media.eq_ignore_ascii_case("application/xhtml+xml"),
            "Expected a feed, received a web page"
        );
    }
    let length = headers
        .get("content-length")
        .map(|v| {
            v.to_str()
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .context("Invalid response length")
        })
        .transpose()?;
    ensure!(
        length.is_none_or(|n| n <= limit),
        "Feed exceeds the download limit"
    );
    let mut body = response.into_body();
    let mut data = Zeroizing::new(Vec::new());
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| anyhow::anyhow!("Feed download interrupted"))?;
        if let Some(chunk) = frame.data_ref() {
            ensure!(
                data.len().saturating_add(chunk.len()) <= limit,
                "Feed exceeds the download limit"
            );
            data.extend_from_slice(chunk);
        }
    }
    ensure!(
        length.is_none_or(|n| n == data.len()),
        "Incomplete feed download"
    );
    Ok(data)
}

pub(super) fn read(input: &Input, cancel: &AtomicBool) -> Result<Vec<String>> {
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    let data = match input {
        Input::File(path) => local(path)?,
        Input::Text(link) => download(link, false, cancel)?,
        Input::Rss(link) => download(link, true, cancel)?,
    };
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    let content = std::str::from_utf8(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))
        .context("The feed must contain UTF-8 text")?;
    let result = if matches!(input, Input::Rss(_)) {
        rss_rows(content)
    } else {
        text_rows(content)
    };
    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
    result
}

fn local(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        path.is_absolute()
            && crate::show::local_file(path)
            && path
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("txt"))
            && path
                .file_name()
                .is_some_and(|v| !v.to_string_lossy().contains(':')),
        "Choose a local .txt file"
    );
    let info = path
        .symlink_metadata()
        .map_err(|_| anyhow::anyhow!("Text file is unavailable"))?;
    ensure!(
        info.is_file() && info.len() <= TEXT_LIMIT as u64,
        "Select a regular .txt file up to 64 KiB"
    );
    let mut bytes = Zeroizing::new(Vec::with_capacity(info.len() as usize));
    std::fs::File::open(path)
        .and_then(|file| file.take(TEXT_LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| anyhow::anyhow!("Could not read the selected text file"))?;
    ensure!(bytes.len() <= TEXT_LIMIT, "Text file exceeds 64 KiB");
    Ok(bytes)
}
fn text_rows(text: &str) -> Result<Vec<String>> {
    ensure!(text.len() <= TEXT_LIMIT, "Text exceeds 64 KiB");
    ensure!(
        !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')),
        "Expected a plain text file"
    );
    // FreeShow numbers individual lines from 1, including blank lines
    // and the final empty line after a terminating newline.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = vec![];
    for line in text.split('\n') {
        ensure!(lines.len() < ROWS, "A feed can contain up to 4096 lines");
        lines.push(line.to_owned());
    }
    Ok(lines)
}
fn entity(value: &str) -> Option<char> {
    let ch = match value {
        "nbsp" => ' ',
        "amp" => '&',
        "quot" => '"',
        "lt" => '<',
        "gt" => '>',
        "apos" => '\'',
        "ndash" => '–',
        "mdash" => '—',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "hellip" => '…',
        "copy" => '©',
        n if n.starts_with("#x") || n.starts_with("#X") => {
            char::from_u32(u32::from_str_radix(&n[2..], 16).ok()?)?
        }
        n if n.starts_with('#') => char::from_u32(n[1..].parse().ok()?)?,
        _ => return None,
    };
    Some(ch)
}
fn suppressed(tag: &str) -> bool {
    ["script", "style", "template", "iframe", "svg"]
        .iter()
        .any(|t| tag.eq_ignore_ascii_case(t))
}
fn plain(source: &str) -> String {
    // RSS descriptions frequently contain escaped or CDATA HTML. Consume
    // it once as inert text. Never open links, fetch media or render markup.
    let mut s = source;
    let mut result = String::new();
    let mut skip: Option<&str> = None;
    while let Some(first) = s.chars().next() {
        s = &s[first.len_utf8()..];
        if first == '<'
            && s.as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || matches!(*c, b'/' | b'!' | b'?'))
        {
            let mut quote = None;
            let end = s.char_indices().find_map(|(i, c)| {
                if quote == Some(c) {
                    quote = None;
                } else if quote.is_none() {
                    if c == '>' {
                        return Some(i);
                    }
                    if matches!(c, '\'' | '"') {
                        quote = Some(c);
                    }
                }
                None
            });
            let Some(end) = end else {
                if skip.is_none() {
                    result.push('<');
                    result.push_str(s);
                }
                break;
            };
            let tag = s[..end].trim();
            s = &s[end + 1..];
            let name = tag
                .trim_start_matches('/')
                .split([' ', '\n', '\t', '\r', '/'])
                .next()
                .unwrap_or_default();
            if tag.starts_with('/') {
                if skip.is_some_and(|saved| name.eq_ignore_ascii_case(saved)) {
                    skip = None;
                }
            } else if skip.is_none() && suppressed(name) && !tag.ends_with('/') {
                skip = Some(name);
            }
            if ["br", "p", "div", "li", "td", "tr", "hr"]
                .iter()
                .any(|t| name.eq_ignore_ascii_case(t))
            {
                result.push(' ');
            }
            continue;
        }
        if skip.is_some() {
            continue;
        }
        let mut c = first;
        if first == '&'
            && let Some(n) = s.as_bytes().iter().take(14).position(|v| *v == b';')
            && let Some(decoded) = entity(&s[..n])
        {
            c = decoded;
            s = &s[n + 1..];
        }
        result.push(if c.is_control() { ' ' } else { c });
    }
    let mut clean = String::new();
    for word in result.split_whitespace() {
        if !clean.is_empty() {
            clean.push(' ');
        }
        clean.push_str(word);
    }
    clean
}
fn collect_text(node: roxmltree::Node, out: &mut String, depth: u8) -> Result<()> {
    // A single bounded traversal avoids rescanning the full ancestor
    // chain for each text node in deeply nested Atom XHTML summaries.
    ensure!(depth <= 32, "Feed item nesting exceeds 32 levels");
    for child in node.children() {
        if child.is_text() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(child.text().unwrap_or_default());
        } else if child.is_element() && !suppressed(child.tag_name().name()) {
            collect_text(child, out, depth + 1)?;
        }
    }
    Ok(())
}
fn field(element: roxmltree::Node, names: &[&str]) -> Result<String> {
    for name in names {
        if let Some(node) = element
            .children()
            .find(|v| v.is_element() && v.tag_name().name() == *name)
        {
            let mut text = String::new();
            collect_text(node, &mut text, 0)?;
            let content = plain(&text);
            if !content.is_empty() {
                return Ok(content);
            }
        }
    }
    Ok(String::new())
}
fn rss_rows(raw: &str) -> Result<Vec<String>> {
    ensure!(raw.len() <= XML_LIMIT, "RSS XML exceeds 2 MiB");
    let doc = roxmltree::Document::parse_with_options(
        raw,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .map_err(|_| anyhow::anyhow!("Invalid or unsupported feed XML"))?;
    let root = doc.root_element();
    let (channel, entry) = match root.tag_name().name() {
        "rss" => (
            root.children()
                .find(|n| n.is_element() && n.tag_name().name() == "channel")
                .context("Missing RSS channel")?,
            "item",
        ),
        "RDF" => (root, "item"),
        "feed" => (root, "entry"),
        _ => anyhow::bail!("Expected RSS or Atom XML"),
    };
    let mut rows = Vec::new();
    let mut size = 0;
    for item in channel
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == entry)
    {
        ensure!(rows.len() < ROWS, "A feed can contain up to 4096 items");
        let title = field(item, &["title"])?;
        let desc = field(item, &["description", "summary", "content", "encoded"])?;
        let row = match (title.is_empty(), desc.is_empty()) {
            (true, _) => desc,
            (_, true) => title,
            _ => format!("{title}: {desc}"),
        };
        size += row.len() + usize::from(!rows.is_empty());
        ensure!(size <= TEXT_LIMIT, "RSS text exceeds 64 KiB");
        rows.push(row);
    }
    ensure!(
        rows.iter().any(|row| !row.is_empty()),
        "No readable feed entries"
    );
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::Full;

    #[test]
    fn https_only_and_secret_paths_are_never_echoed() {
        let link = Link::parse("https://Local.Example:8443/hidden/file.txt?token=secret").unwrap();
        assert_eq!(link.host, "local.example:8443");
        let req = link.request(false).unwrap();
        assert_eq!(
            req.uri().path_and_query().unwrap().as_str(),
            "/hidden/file.txt?token=secret"
        );
        assert_eq!(req.method(), "GET");
        assert!(
            !req.headers().contains_key("cookie") && !req.headers().contains_key("authorization")
        );
        assert_ne!(
            req.headers()["accept"],
            link.request(true).unwrap().headers()["accept"]
        );
        for bad in [
            "webcal://host/secret",
            "//host/secret",
            "http://host/secret",
            "https://user:secret@example.org",
            "https://user@example.org/secret",
            "https://host/secret#fragment",
            "https://host/secret\r\nHeader",
            "file:///secret",
            "https:///secret",
            "https://host\\secret",
        ] {
            let msg = Link::parse(bad).err().unwrap().to_string();
            assert!(!msg.contains("secret"));
        }
        for input in [Input::Text(link.clone()), Input::Rss(link)] {
            assert!(read(&input, &AtomicBool::new(true)).is_err());
        }
    }
    #[test]
    fn mock_http_enforces_bounds_and_rejects_redirects_login_pages_and_partial_data() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let run = |code: u16, size: usize, media: &str, body: &'static str| {
            rt.block_on(accept(
                Response::builder()
                    .status(code)
                    .header("content-type", media)
                    .header("content-length", size)
                    .header("location", "https://host.example/secret")
                    .body(Full::new(Bytes::from_static(body.as_bytes())))
                    .unwrap(),
                16,
            ))
        };
        for (status, len, mime, text) in [
            (301, 0, "text/plain", ""),
            (307, 0, "text/plain", ""),
            (206, 0, "text/plain", ""),
            (200, 2, "text/html; charset=utf-8", "hi"),
            (200, 17, "text/plain", ""),
            (200, 0, "text/plain", "abcdefghijklmnopq"),
            (200, 3, "text/plain", "ab"),
        ] {
            assert!(
                !run(status, len, mime, text)
                    .unwrap_err()
                    .to_string()
                    .contains("secret")
            );
        }
        assert_eq!(&**run(200, 3, "text/plain", "abc").unwrap(), b"abc");
    }
    #[test]
    fn local_txt_is_utf8_normalizes_newlines_and_keeps_blank_rows() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("board.TXT");
        let read_file = || read(&Input::File(p.clone()), &AtomicBool::new(false));
        std::fs::write(&p, "\u{feff}Café\r\n\r開場\n").unwrap();
        assert_eq!(read_file().unwrap(), ["Café", "", "開場", ""]);
        std::fs::write(&p, "").unwrap();
        assert_eq!(read_file().unwrap(), [""]);
        std::fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
        assert!(read_file().is_err());
        std::fs::write(&p, [b'a', 0, b'b']).unwrap();
        assert!(read_file().is_err());
        std::fs::write(&p, vec![b'A'; TEXT_LIMIT + 1]).unwrap();
        assert!(read_file().is_err());
        assert!(local(Path::new("relative.txt")).is_err());
        let q = tmp.path().join("settings.json");
        std::fs::write(&q, "plain text").unwrap();
        assert!(local(&q).is_err());
        #[cfg(unix)]
        {
            let sym = tmp.path().join("linked.txt");
            std::os::unix::fs::symlink(&q, &sym).unwrap();
            assert!(local(&sym).is_err());
        }
    }
    #[test]
    fn rss_extracts_rows_without_external_markup_or_nested_items() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0"><channel><title>Private channel title</title>
        <item><title>News &amp; Events</title><description><![CDATA[<p>Doors&nbsp;open</p><img src="https://example.invalid/secret"><script>hidden</script><p>At 9:30 &#x2014; today</p>]]></description><link>https://example.invalid/secret</link></item>
        <item><title><![CDATA[Late <b>opening</b>]]></title><description>First &lt;br/&gt; Second</description></item>
        <item><title>Solo</title></item><item><description>Read only</description></item>
        <item><link>https://example.invalid/secret</link></item></channel></rss>"#;
        assert_eq!(
            rss_rows(xml).unwrap(),
            [
                "News & Events: Doors open At 9:30 — today",
                "Late opening: First Second",
                "Solo",
                "Read only",
                ""
            ]
        );
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Héllo</title>
            <summary type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><p>Ready</p><p>Set</p></div></summary></entry></feed>"#;
        assert_eq!(rss_rows(atom).unwrap(), ["Héllo: Ready Set"]);
        assert_eq!(plain("2 &lt; 5 &amp; 5 &gt; 3"), "2 < 5 & 5 > 3");
    }
    #[test]
    fn rejects_external_entities_malformed_xml_and_oversized_feeds() {
        for bad in [
            r#"<!DOCTYPE rss [<!ENTITY a SYSTEM "https://example.invalid/secret">]><rss><channel><item><title>&a;</title></item></channel></rss>"#,
            "<rss><channel></channel></rss>",
            "<html>secret</html>",
            "<rss><channel><item><title>secret</title></channel></rss>",
        ] {
            assert!(!rss_rows(bad).unwrap_err().to_string().contains("secret"));
        }
        assert_eq!(text_rows(&"\n".repeat(ROWS - 1)).unwrap().len(), ROWS);
        assert!(text_rows(&"\n".repeat(ROWS)).is_err());
        assert_eq!(
            text_rows(&"x".repeat(TEXT_LIMIT)).unwrap()[0].len(),
            TEXT_LIMIT
        );
        assert!(text_rows(&"x".repeat(TEXT_LIMIT + 1)).is_err());
        let deep = format!(
            "<rss><channel><item><title>{}test{}</title></item></channel></rss>",
            "<b>".repeat(35),
            "</b>".repeat(35)
        );
        assert!(rss_rows(&deep).is_err());
        let many = format!(
            "<rss><channel>{}</channel></rss>",
            "<item><title>Row</title></item>".repeat(ROWS + 1)
        );
        assert!(rss_rows(&many).is_err());
        let huge = format!(
            "<rss><channel><item><title>{}</title></item></channel></rss>",
            "x".repeat(TEXT_LIMIT + 1)
        );
        assert!(rss_rows(&huge).is_err());
    }
}
