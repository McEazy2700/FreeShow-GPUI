//! Native publish-only RTMP v3 over TCP or verified rustls. No redirects,
//! downloads, server-supplied destinations, callbacks or executable scripts.
mod amf;
mod chunks;
mod media;
mod socket;
#[cfg(test)]
mod tests;

use amf::{Encoder, Event};
use anyhow::{Context, Result, bail, ensure};
use chunks::{Decoder, Message};
use socket::Socket;
use std::{
    sync::atomic::{AtomicBool, Ordering::Acquire},
    time::{Duration, Instant},
};
use url::Host;
use zeroize::Zeroizing;

pub(super) struct Target {
    host: String,
    port: u16,
    secure: bool,
    address: Zeroizing<String>,
    app: Zeroizing<String>,
    key: Zeroizing<String>,
}

impl Target {
    pub fn parse(url: &str, key: &str) -> Result<Self> {
        const BAD: &str = "Use a streaming server URL and an application path without credentials, query or fragment";
        ensure!(
            (1..=2048).contains(&key.len())
                && key.bytes().all(|b| b.is_ascii_graphic())
                && !key.contains("://"),
            "Enter a separate stream key"
        );
        ensure!(
            url.len() <= 1024
                && url
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !b"@\\%?#".contains(&b)),
            BAD
        );
        let (scheme, rest) = url.split_once("://").context(BAD)?;
        ensure!(
            matches!(scheme, "rtmps" | "rtmp"),
            "Use RTMPS or private RTMP"
        );
        let secure = scheme == "rtmps";
        let (authority, path) = rest.split_once('/').context(BAD)?;
        let app = path.strip_suffix('/').unwrap_or(path);
        ensure!(
            app.split('/').all(|s| !matches!(s, "" | "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))),
            BAD
        );
        let (raw_host, suffix) = if authority.starts_with('[') {
            authority.split_at(authority.find(']').context(BAD)? + 1)
        } else {
            authority.split_at(authority.find(':').unwrap_or(authority.len()))
        };
        let port = if suffix.is_empty() {
            if secure { 443 } else { 1935 }
        } else {
            let value = suffix.strip_prefix(':').context(BAD)?;
            ensure!(
                value.len() <= 5
                    && !value.starts_with('0')
                    && value.bytes().all(|b| b.is_ascii_digit()),
                BAD
            );
            value.parse::<u16>().ok().filter(|n| *n > 0).context(BAD)?
        };
        let parsed = Host::parse(raw_host).map_err(|_| anyhow::anyhow!(BAD))?;
        ensure!(parsed.to_string().eq_ignore_ascii_case(raw_host), BAD);
        let (host, private) = match parsed {
            Host::Ipv4(ip) => (ip.to_string(), ip.is_private() || ip.is_loopback()),
            Host::Ipv6(ip) => (ip.to_string(), ip.is_unique_local() || ip.is_loopback()),
            Host::Domain(name) => {
                ensure!(
                    name.len() <= 253
                        && name.split('.').all(|s| (1..=63).contains(&s.len())
                            && !s.starts_with('-')
                            && !s.ends_with('-')
                            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
                    BAD
                );
                (name, false)
            }
        };
        ensure!(
            secure || private,
            "Plaintext RTMP requires a numeric loopback or private address"
        );
        Ok(Self {
            host,
            port,
            secure,
            address: Zeroizing::new(url.trim_end_matches('/').to_owned()),
            app: Zeroizing::new(app.into()),
            key: Zeroizing::new(key.into()),
        })
    }
    /// Safe for the review panel. Both the app path and key remain hidden.
    pub fn server(&self) -> String {
        let scheme = if self.secure { "rtmps" } else { "rtmp" };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{scheme}://{host}:{}", self.port)
    }
    pub fn connect(self, stop: &AtomicBool) -> Result<Publisher> {
        let until = Instant::now() + Duration::from_secs(15);
        let mut io = Socket::open(&self, stop, until)?;
        handshake(&mut io, stop, until)?;
        let mut link = Link::new(io);
        check(stop, until)?;
        link.control(1, &(chunks::CHUNK as u32).to_be_bytes())?;
        link.chunk = chunks::CHUNK;
        link.command(0, Encoder::connect(&self.app, &self.address))?;
        ensure!(
            link.wait(stop, until)? == Event::Connected,
            "RTMP connection refused"
        );
        check(stop, until)?;
        link.command(0, Encoder::create())?;
        let Event::Created(stream) = link.wait(stop, until)? else {
            bail!("RTMP creation refused")
        };
        check(stop, until)?;
        link.stream = stream;
        link.command(stream, Encoder::publish(&self.key))?;
        drop(self);
        ensure!(
            link.wait(stop, until)? == Event::Published,
            "RTMP publish was not accepted"
        );
        check(stop, until)?;
        Ok(Publisher {
            link,
            avc: Default::default(),
            audio: Vec::new(),
            rate: None,
            aac: None,
            last: [None, None],
        })
    }
}

fn check(stop: &AtomicBool, until: Instant) -> Result<()> {
    ensure!(!stop.load(Acquire), "Streaming cancelled");
    ensure!(Instant::now() < until, "Streaming server timed out");
    Ok(())
}
fn handshake(io: &mut Socket, stop: &AtomicBool, until: Instant) -> Result<()> {
    check(stop, until)?;
    // Simple handshake, C1 version bytes are zero. The peer must echo the
    // random field. Authentication and secrecy on public networks use TLS.
    let mut hello = [0u8; 1537];
    hello[0] = 3;
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut hello[9..])
        .map_err(|_| anyhow::anyhow!("Cannot initialize RTMP handshake"))?;
    io.send(&hello)?;
    let mut remote = [0u8; 1537];
    io.fill(&mut remote, stop, until)?;
    ensure!(remote[0] == 3, "Expected RTMP version 3");
    remote[5..9].fill(0);
    io.send(&remote[1..])?;
    io.fill(&mut remote[1..], stop, until)?;
    ensure!(remote[9..] == hello[9..], "RTMP handshake did not match");
    Ok(())
}

struct Link {
    io: Socket,
    stream: u32,
    chunk: usize,
    decoder: Decoder,
    window: u32,
    received: u32,
    ack: u32,
    outgoing: Vec<u8>,
}
impl Link {
    fn new(io: Socket) -> Self {
        Self {
            io,
            stream: 0,
            chunk: chunks::DEFAULT,
            decoder: Decoder::new(),
            window: 0,
            received: 0,
            ack: 0,
            outgoing: Vec::new(),
        }
    }
    fn command(&mut self, stream: u32, body: Encoder) -> Result<()> {
        // Keep credentials out of reusable video and control buffers.
        let mut encoded = Zeroizing::new(Vec::new());
        chunks::encode(&mut encoded, self.chunk, 3, 20, stream, 0, &body.0)?;
        self.io.send(&encoded)
    }
    fn control(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        chunks::encode(&mut self.outgoing, self.chunk, 2, kind, 0, 0, body)?;
        self.io.send(&self.outgoing)
    }
    fn media(&mut self, kind: u8, ts: u32, body: &[u8]) -> Result<()> {
        let channel = match kind {
            8 => 4,
            9 => 6,
            _ => 5,
        };
        chunks::encode(
            &mut self.outgoing,
            self.chunk,
            channel,
            kind,
            self.stream,
            ts,
            body,
        )?;
        self.io.send(&self.outgoing)
    }
    fn handle(&mut self, m: Message) -> Result<Event> {
        let data = m.body.as_slice();
        const BAD: &str = "Malformed RTMP server response";
        if (1..=6).contains(&m.kind) {
            ensure!(m.stream == 0, BAD);
        }
        match m.kind {
            1 | 2 => {} // Chunk size and abort are applied by the decoder.
            3 => ensure!(data.len() == 4, BAD),
            4 => {
                ensure!(data.len() >= 2, BAD);
                if data[..2] == [0, 6] {
                    ensure!(data.len() == 6, BAD);
                    let mut pong = [0u8; 6];
                    pong[1] = 7;
                    pong[2..].copy_from_slice(&data[2..]);
                    self.control(4, &pong)?;
                }
            }
            5 => {
                ensure!(data.len() == 4, BAD);
                self.window = u32::from_be_bytes(data.try_into()?);
                ensure!(self.window > 0, BAD);
            }
            6 => {
                ensure!(data.len() == 5 && data[4] <= 2, BAD);
                self.control(5, &data[..4])?;
            }
            17 | 20 => {
                let bytes = if m.kind == 17 {
                    data.strip_prefix(&[0]).context(BAD)?
                } else {
                    data
                };
                let event = amf::event(bytes)?;
                match event {
                    Event::Published => ensure!(self.stream != 0 && m.stream == self.stream, BAD),
                    Event::Created(_) | Event::Connected => ensure!(m.stream == 0, BAD),
                    Event::Other => {}
                }
                return Ok(event);
            }
            _ => {}
        }
        Ok(Event::Other)
    }
    fn read(&mut self, blocking: bool) -> Result<(usize, Event)> {
        let mut bytes = Zeroizing::new([0u8; 8192]);
        let count = self.io.receive(&mut bytes[..], blocking)?;
        if count == 0 {
            return Ok((0, Event::Other));
        }
        let mut answer = Event::Other;
        for message in self.decoder.push(&bytes[..count])? {
            let event = self.handle(message)?;
            if event != Event::Other {
                ensure!(answer == Event::Other, "Unexpected RTMP command sequence");
                answer = event;
            }
        }
        self.received = self.received.wrapping_add(count as u32);
        if self.window != 0 && self.received.wrapping_sub(self.ack) >= self.window {
            self.control(3, &self.received.to_be_bytes())?;
            self.ack = self.received;
        }
        Ok((count, answer))
    }
    fn wait(&mut self, stop: &AtomicBool, until: Instant) -> Result<Event> {
        let mut total = 0;
        loop {
            check(stop, until)?;
            let (n, answer) = self.read(true)?;
            total += n;
            ensure!(total <= 256 * 1024, "Excess RTMP handshake data");
            if answer != Event::Other {
                return Ok(answer);
            }
        }
    }
    fn poll(&mut self) -> Result<()> {
        // TCP/TLS fragmentation is independent of RTMP chunk boundaries.
        // Bound work per packet without treating several short reads as a flood.
        let mut total = 0;
        for _ in 0..8 {
            let (n, event) = self.read(false)?;
            ensure!(event == Event::Other, "Unexpected RTMP server command");
            total += n;
            ensure!(total <= 32 * 1024, "Excess RTMP server data");
            if n == 0 {
                break;
            }
        }
        Ok(())
    }
}

pub(super) struct Publisher {
    link: Link,
    avc: media::Avc,
    audio: Vec<u8>,
    rate: Option<u32>,
    aac: Option<u32>,
    last: [Option<u32>; 2],
}
impl Publisher {
    pub fn metadata(&mut self, width: u32, height: u32, fps: u32, rate: u32) -> Result<()> {
        ensure!(
            (1..=16384).contains(&width)
                && (1..=16384).contains(&height)
                && (1..=240).contains(&fps),
            "Invalid stream dimensions or frame rate"
        );
        if rate != 0 {
            media::aac_config(rate)?;
        }
        self.link.poll()?;
        self.rate = Some(rate);
        self.link
            .media(18, 0, &Encoder::metadata(width, height, fps, rate).0)
    }
    fn timestamp(&mut self, lane: usize, ms: u32) -> Result<()> {
        ensure!(
            self.last[lane].is_none_or(|previous| ms.wrapping_sub(previous) <= i32::MAX as u32),
            "Stream timestamp moved backwards"
        );
        self.last[lane] = Some(ms);
        Ok(())
    }
    pub fn video(&mut self, annex_b: &[u8], timestamp_ms: u32) -> Result<()> {
        self.link.poll()?;
        self.avc.packet(annex_b)?;
        if self.avc.frame.is_empty() {
            return Ok(());
        }
        self.timestamp(0, timestamp_ms)?;
        if !self.avc.record.is_empty() {
            self.link.media(9, timestamp_ms, &self.avc.record)?;
        }
        self.link.media(9, timestamp_ms, &self.avc.frame)
    }
    pub fn audio(&mut self, raw_aac: &[u8], rate: u32, timestamp_ms: u32) -> Result<()> {
        ensure!(
            self.rate.is_none_or(|r| r == rate) && rate != 0,
            "AAC sample rate does not match stream"
        );
        ensure!(
            (1..=8191).contains(&raw_aac.len())
                && !(raw_aac.len() >= 2 && raw_aac[0] == 0xff && (raw_aac[1] & 0xf6) == 0xf0),
            "Expected one raw AAC frame without ADTS"
        );
        let config = media::aac_config(rate)?;
        self.link.poll()?;
        self.timestamp(1, timestamp_ms)?;
        if self.aac != Some(rate) {
            self.link.media(8, timestamp_ms, &config)?;
            self.aac = Some(rate);
        }
        self.audio.clear();
        self.audio.extend_from_slice(&[0xaf, 1]);
        self.audio.extend_from_slice(raw_aac);
        self.link.media(8, timestamp_ms, &self.audio)
    }
}
