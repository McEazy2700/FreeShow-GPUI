//! One HTTP/1.1 request per pinned TCP connection. Reading from a rustls
//! stream keeps SDP and bearer headers out of reusable HTTP client pools.
use super::{BAD, LIMIT, Origin, check};
use anyhow::{Context, Result, bail, ensure};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const MAX_HEAD: usize = 16 * 1024;
const MAX_WIRE: usize = MAX_HEAD + LIMIT + 16 * 1024;
// rustls can issue multiple underlying reads per handshake step or
// application read. Check the deadline on each one so an endpoint that
// trickles TLS records cannot keep a cancelled publication alive.
struct Socket<'a> {
    tcp: TcpStream,
    stop: &'a AtomicBool,
    deadline: Instant,
}
impl Socket<'_> {
    fn ready(&self) -> io::Result<()> {
        if self.stop.load(std::sync::atomic::Ordering::Acquire) || Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}
impl Read for Socket<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.ready()?;
        self.tcp.read(buf)
    }
}
impl Write for Socket<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.ready()?;
        self.tcp.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.ready()?;
        self.tcp.flush()
    }
}
enum Wire<'a> {
    Plain(Socket<'a>),
    Secure(Box<StreamOwned<ClientConnection, Socket<'a>>>),
}
pub(super) struct Connection<'a> {
    wire: Wire<'a>,
    input: Zeroizing<Vec<u8>>,
    at: usize,
    stop: &'a AtomicBool,
    deadline: Instant,
}
enum Framing {
    Size(usize),
    Chunks,
    Close,
}
pub(super) struct Header {
    pub status: u16,
    pub location: Option<Zeroizing<String>>,
    framing: Option<Framing>,
    sdp: bool,
}
fn one<'a>(fields: &[httparse::Header<'a>], name: &str) -> Option<Option<&'a str>> {
    let mut values = fields.iter().filter(|h| h.name.eq_ignore_ascii_case(name));
    let Some(first) = values.next() else {
        return Some(None);
    };
    if values.next().is_some() {
        return None;
    }
    Some(Some(
        std::str::from_utf8(first.value)
            .ok()?
            .trim_matches([' ', '\t']),
    ))
}
fn framing(fields: &[httparse::Header<'_>]) -> Option<Framing> {
    if !one(fields, "Content-Encoding")?.is_none_or(|v| v.eq_ignore_ascii_case("identity")) {
        return None;
    }
    match (
        one(fields, "Content-Length")?,
        one(fields, "Transfer-Encoding")?,
    ) {
        (Some(size), None) if size.bytes().all(|b| b.is_ascii_digit()) => {
            let n = size.parse::<usize>().ok()?;
            (n <= LIMIT).then_some(Framing::Size(n))
        }
        (None, Some(v)) if v.eq_ignore_ascii_case("chunked") => Some(Framing::Chunks),
        (None, None) => Some(Framing::Close),
        _ => None,
    }
}
fn again(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}
impl<'a> Connection<'a> {
    pub fn open(
        origin: &Origin,
        address: SocketAddr,
        stop: &'a AtomicBool,
        limit: Duration,
    ) -> Result<Self> {
        let deadline = Instant::now() + limit;
        check(stop, deadline)?;
        let tcp = TcpStream::connect_timeout(&address, Duration::from_secs(2))
            .map_err(|_| anyhow::anyhow!("Could not reach WHIP server"))?;
        tcp.set_read_timeout(Some(Duration::from_millis(200)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(2)))?;
        tcp.set_nodelay(true)?;
        let mut tcp = Socket {
            tcp,
            stop,
            deadline,
        };
        let wire = if origin.secure {
            let mut trust = RootCertStore::empty();
            trust.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            ensure!(!trust.is_empty(), "System certificate store unavailable");
            #[allow(deprecated)]
            let config = ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(trust)
            .with_no_client_auth();
            let server = origin
                .host
                .clone()
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid WHIP server name"))?;
            let mut client = ClientConnection::new(Arc::new(config), server)?;
            while client.is_handshaking() {
                check(stop, deadline)?;
                match client.complete_io(&mut tcp) {
                    Ok((0, 0)) => bail!("WHIP TLS connection closed"),
                    Ok(_) => {}
                    Err(e) if again(&e) => {}
                    Err(_) => bail!("WHIP TLS handshake or certificate check failed"),
                }
            }
            Wire::Secure(Box::new(StreamOwned::new(client, tcp)))
        } else {
            Wire::Plain(tcp)
        };
        Ok(Self {
            wire,
            stop,
            deadline,
            input: Zeroizing::new(Vec::with_capacity(MAX_WIRE)),
            at: 0,
        })
    }
    pub fn send(
        &mut self,
        origin: &Origin,
        path: &str,
        token: &str,
        body: Option<&str>,
    ) -> Result<()> {
        let method = if body.is_some() { "POST" } else { "DELETE" };
        let mut raw = Zeroizing::new(Vec::with_capacity(
            path.len() + token.len() + body.unwrap_or_default().len() + 1024,
        ));
        write!(
            raw,
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: FreeShow-GPUI/1.0\r\nConnection: close\r\n",
            origin.authority()
        )?;
        if !token.is_empty() {
            write!(raw, "Authorization: Bearer {token}\r\n")?;
        }
        if let Some(data) = body {
            write!(
                raw,
                "Accept: application/sdp\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n",
                data.len()
            )?;
            raw.extend_from_slice(data.as_bytes());
        } else {
            raw.extend_from_slice(b"Content-Length: 0\r\n\r\n");
        }
        let writer: &mut dyn Write = match &mut self.wire {
            Wire::Plain(tcp) => tcp,
            Wire::Secure(tls) => tls.as_mut(),
        };
        let mut offset = 0;
        while offset < raw.len() {
            check(self.stop, self.deadline)?;
            let n = writer
                .write(&raw[offset..])
                .map_err(|_| anyhow::anyhow!("WHIP request failed"))?;
            ensure!(n > 0, "WHIP server closed");
            offset += n;
        }
        writer
            .flush()
            .map_err(|_| anyhow::anyhow!("WHIP request failed"))
    }
    fn read(&mut self) -> Result<bool> {
        let mut chunk = Zeroizing::new([0u8; 4096]);
        loop {
            check(self.stop, self.deadline)?;
            let reader: &mut dyn Read = match &mut self.wire {
                Wire::Plain(tcp) => tcp,
                Wire::Secure(tls) => tls.as_mut(),
            };
            match reader.read(&mut chunk[..]) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    ensure!(self.input.len() + n <= MAX_WIRE, "WHIP response too large");
                    self.input.extend_from_slice(&chunk[..n]);
                    return Ok(true);
                }
                Err(e) if again(&e) => {}
                Err(_) => bail!("WHIP response interrupted"),
            }
        }
    }
    fn find(&mut self, sep: &[u8], cap: usize) -> Result<usize> {
        let mut start = self.at;
        loop {
            if let Some(pos) = self.input[start..]
                .windows(sep.len())
                .position(|s| s == sep)
            {
                let end = start + pos + sep.len();
                ensure!(end - self.at <= cap, BAD);
                return Ok(end);
            }
            ensure!(self.input.len() - self.at < cap, BAD);
            start = self.input.len().saturating_sub(sep.len() - 1).max(self.at);
            ensure!(self.read()?, BAD);
        }
    }
    pub fn header(&mut self) -> Result<Header> {
        let end = self.find(b"\r\n\r\n", MAX_HEAD)?;
        let mut fields = [httparse::EMPTY_HEADER; 64];
        let mut reply = httparse::Response::new(&mut fields);
        ensure!(
            matches!(reply.parse(&self.input[..end]),Ok(httparse::Status::Complete(n)) if n==end),
            BAD
        );
        let status = reply.code.context(BAD)?;
        self.at = end;
        let location = one(reply.headers, "Location")
            .flatten()
            .map(|s| Zeroizing::new(s.into()));
        let sdp = one(reply.headers, "Content-Type")
            .flatten()
            .is_some_and(|s| {
                let mut parts = s.split(';');
                parts
                    .next()
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/sdp"))
                    && parts.all(|p| {
                        p.trim().eq_ignore_ascii_case("charset=utf-8")
                            || p.trim().eq_ignore_ascii_case("charset=\"utf-8\"")
                    })
            });
        Ok(Header {
            status,
            location,
            framing: framing(reply.headers),
            sdp,
        })
    }
    fn through(&mut self, end: usize) -> Result<()> {
        while self.input.len() < end {
            ensure!(self.read()?, BAD);
        }
        Ok(())
    }
    pub fn answer(&mut self, head: Header) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(head.sdp, "Expected an application/sdp answer");
        let mut data = Zeroizing::new(Vec::with_capacity(LIMIT));
        match head.framing.context(BAD)? {
            Framing::Size(n) => {
                self.through(self.at + n)?;
                ensure!(self.input.len() == self.at + n, BAD);
                data.extend_from_slice(&self.input[self.at..]);
            }
            Framing::Close => {
                while self.read()? {
                    ensure!(self.input.len() - self.at <= LIMIT, BAD);
                }
                ensure!(self.input.len() - self.at <= LIMIT, BAD);
                data.extend_from_slice(&self.input[self.at..]);
            }
            Framing::Chunks => {
                for _ in 0..1024 {
                    let line = self.find(b"\r\n", 256)?;
                    let raw = self.input[self.at..line - 2]
                        .split(|b| *b == b';')
                        .next()
                        .context(BAD)?;
                    ensure!(
                        (1..=8).contains(&raw.len()) && raw.iter().all(u8::is_ascii_hexdigit),
                        BAD
                    );
                    let n = usize::from_str_radix(std::str::from_utf8(raw)?, 16)
                        .ok()
                        .filter(|n| *n <= LIMIT - data.len())
                        .context(BAD)?;
                    self.through(line + n + 2)?;
                    ensure!(&self.input[line + n..line + n + 2] == b"\r\n", BAD);
                    self.at = line + n + 2;
                    if n == 0 {
                        ensure!(self.input.len() == self.at, BAD);
                        return Ok(data);
                    }
                    data.extend_from_slice(&self.input[line..line + n]);
                }
                bail!("Excess WHIP response chunks");
            }
        }
        Ok(data)
    }
}
