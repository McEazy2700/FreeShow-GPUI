//! FreeShow Remote. Strictly one Engine.IO 4 session, default namespace,
//! direct WebSocket transport. No polling upgrade, redirects or reconnects.
mod output;
#[cfg(test)]
mod tests;

use super::{Connection, Queued, Update};
use anyhow::{Context as _, Result, bail, ensure};
use output::Output;
use serde_json::{Value as V, json};
use std::{
    io::{ErrorKind, Write},
    net::{SocketAddr, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Acquire},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Error, HandshakeError, Message, WebSocket, client::client_with_config,
    protocol::WebSocketConfig,
};
use zeroize::Zeroizing;

const SIZE: usize = 4 * 1024 * 1024;
const INVALID: &str = "Invalid FreeShow Remote response";
const CLOSED: &str = "Remote disconnected. Check the host before reconnecting.";
const BUSY: &str = "Remote is not responding";
type Socket = WebSocket<TcpStream>;

fn address(raw: &str) -> Result<SocketAddr> {
    const INVALID: &str = "Use a private IP and port, e.g. 192.168.1.10:5510";
    let raw = raw.trim();
    let host = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("ws://"))
        .unwrap_or(raw);
    let host = host.strip_suffix('/').unwrap_or(host);
    let addr: SocketAddr = host.parse().ok().context(INVALID)?;
    let private = match addr {
        SocketAddr::V4(v) => v.ip().is_loopback() || v.ip().is_private(),
        SocketAddr::V6(v) => {
            v.scope_id() == 0 && (v.ip().is_loopback() || v.ip().is_unique_local())
        }
    };
    ensure!(private && addr.port() != 0 && !host.contains('%'), INVALID);
    Ok(addr)
}

pub(super) fn connect(raw: &str, password: Zeroizing<String>) -> Result<Connection> {
    let address = address(raw)?;
    ensure!(
        password.len() <= 4096 && !password.chars().any(char::is_control),
        "Invalid remote password"
    );
    let latest = Arc::new(Mutex::new(None));
    let stopped = Arc::new(AtomicBool::new(false));
    let (send, rx) = mpsc::sync_channel(4);
    let out = latest.clone();
    let stop = stopped.clone();
    thread::Builder::new()
        .name("freeshow-remote".into())
        .spawn(move || {
            if let Err(error) = run(address, password, &stop, &rx, &out)
                && !stop.load(Acquire)
                && let Ok(mut state) = out.lock()
            {
                *state = Some(Err(error.to_string()));
            }
        })
        .context("Could not start remote controller")?;
    Ok(Connection {
        send,
        latest,
        stopped,
    })
}

fn open(addr: SocketAddr, stop: &AtomicBool) -> Result<Socket> {
    let url = format!("ws://{addr}/socket.io/?EIO=4&transport=websocket");
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|_| anyhow::anyhow!("Cannot connect. Check the FreeShow Remote port."))?;
    tcp.set_nodelay(true)?;
    tcp.set_nonblocking(true)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(SIZE))
        .max_frame_size(Some(SIZE))
        .write_buffer_size(0)
        .max_write_buffer_size(64 * 1024);
    let start = Instant::now();
    let mut handshake = client_with_config(url.as_str(), tcp, Some(config));
    loop {
        match handshake {
            Ok((socket, _)) => return Ok(socket),
            Err(HandshakeError::Interrupted(mid))
                if start.elapsed() < Duration::from_secs(4) && !stop.load(Acquire) =>
            {
                thread::sleep(Duration::from_millis(5));
                handshake = mid.handshake();
            }
            _ => bail!("FreeShow Remote WebSocket unavailable"),
        }
    }
}
fn flush(ws: &mut Socket) -> Result<()> {
    let start = Instant::now();
    loop {
        match ws.flush() {
            Ok(()) => return Ok(()),
            Err(Error::Io(e))
                if e.kind() == ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_secs(1) =>
            {
                thread::sleep(Duration::from_millis(3))
            }
            _ => bail!(CLOSED),
        }
    }
}
fn write(ws: &mut Socket, packet: String) -> Result<()> {
    match ws.send(Message::Text(packet.into())) {
        Ok(()) => Ok(()),
        // A nonblocking write may have already buffered the frame.
        // Only flush that frame. Never repeat a transport command.
        Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => flush(ws),
        _ => bail!(CLOSED),
    }
}
fn emit(ws: &mut Socket, id: &str, channel: &str, data: V) -> Result<()> {
    write(
        ws,
        format!(
            "42{}",
            json!(["REMOTE",{"id":id,"channel":channel,"data":data}])
        ),
    )
}

/// The only packet containing a password. Keep it out of the WebSocket
/// library's frame tracing and reusable output buffer. Flush existing data,
/// then write one FIN text frame with the required fresh client mask.
fn access(ws: &mut Socket, id: &str, password: &str, stop: &AtomicBool) -> Result<()> {
    #[derive(serde::Serialize)]
    struct Access<'a> {
        id: &'a str,
        channel: &'static str,
        data: &'a str,
    }
    flush(ws)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(password.len() * 6 + 512));
    bytes.resize(8, 0u8);
    bytes.extend_from_slice(b"42");
    serde_json::to_writer(
        &mut *bytes,
        &(
            "REMOTE",
            Access {
                id,
                channel: "ACCESS",
                data: password,
            },
        ),
    )
    .map_err(|_| anyhow::anyhow!("Cannot encode remote password"))?;
    let len = bytes.len() - 8;
    let start = if len < 126 {
        bytes[3] = 128 | len as u8;
        2
    } else {
        bytes[1] = 128 | 126;
        bytes[2..4].copy_from_slice(&(len as u16).to_be_bytes());
        0
    };
    bytes[start] = 0x81;
    let mask = uuid::Uuid::new_v4();
    bytes[4..8].copy_from_slice(&mask.as_bytes()[..4]);
    for (i, b) in bytes[8..].iter_mut().enumerate() {
        *b ^= mask.as_bytes()[i % 4];
    }
    let mut sent = start;
    let since = Instant::now();
    while sent < bytes.len() {
        ensure!(
            !stop.load(Acquire) && since.elapsed() < Duration::from_secs(1),
            BUSY
        );
        match ws.get_mut().write(&bytes[sent..]) {
            Ok(0) => bail!(CLOSED),
            Ok(n) => sent += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(3)),
            _ => bail!(CLOSED),
        }
    }
    Ok(())
}

fn parse(raw: &str) -> Result<V> {
    // Bound allocation even for a densely nested array of tiny values.
    ensure!(
        raw.len() <= SIZE
            && raw
                .bytes()
                .filter(|&c| matches!(c, b',' | b'[' | b'{'))
                .take(200001)
                .count()
                <= 200000,
        "Remote document too large"
    );
    serde_json::from_str(raw).map_err(|_| anyhow::anyhow!(INVALID))
}
fn sid(v: &V) -> Result<&str> {
    v["sid"]
        .as_str()
        .filter(|id| {
            (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .context(INVALID)
}
struct Session {
    heartbeat: Option<Duration>,
    id: Option<String>,
    password: Option<Zeroizing<String>>,
    connected: bool,
    output: Output,
}
impl Session {
    fn receive(&mut self, ws: &mut Socket, packet: &str, stop: &AtomicBool) -> Result<bool> {
        if packet == "2" && self.heartbeat.is_some() {
            write(ws, "3".into())?;
            return Ok(false);
        }
        if self.heartbeat.is_none() {
            let hello = parse(packet.strip_prefix('0').context(INVALID)?)?;
            sid(&hello)?;
            let interval = hello["pingInterval"].as_u64().context(INVALID)?;
            let timeout = hello["pingTimeout"].as_u64().context(INVALID)?;
            self.heartbeat = Some(Duration::from_millis(
                interval.saturating_add(timeout).clamp(5000, 90000),
            ));
            write(ws, "40".into())?;
            return Ok(false);
        }
        let Some(id) = &self.id else {
            let namespace = parse(packet.strip_prefix("40").context(INVALID)?)?;
            let id = sid(&namespace)?;
            emit(ws, id, "PASSWORD", V::Null)?;
            self.id = Some(id.to_owned());
            return Ok(false);
        };
        if matches!(packet, "1" | "41") || packet.starts_with("44") {
            bail!(CLOSED);
        }
        let packet = parse(packet.strip_prefix("42").context(INVALID)?)?;
        if packet[0] != "REMOTE" {
            return Ok(false);
        }
        let event = &packet[1];
        if !event["id"].is_null() && event["id"] != id.as_str() {
            return Ok(false);
        }
        let channel = event["channel"].as_str().context(INVALID)?;
        let data = &event["data"];
        if channel == "ERROR" {
            match data["key"].as_str() {
                Some("wrongPass") => bail!("Incorrect remote password"),
                Some("overLimit") => bail!("Remote connection limit reached"),
                _ => bail!("Remote host refused the request"),
            }
        }
        if !self.connected {
            match channel {
                "PASSWORD" if data["password"] == true => {
                    let password = self.password.take().context(INVALID)?;
                    ensure!(!password.is_empty(), "Enter the FreeShow Remote password");
                    access(ws, id, &password, stop)?;
                }
                "ACCESS" if data.is_null() || data == true => {
                    self.password = None;
                    self.connected = true;
                    emit(ws, id, "API:get_output", V::Null)?;
                }
                _ => {}
            }
            return Ok(false);
        }
        self.output.update(channel, data)
    }
}
fn run(
    addr: SocketAddr,
    password: Zeroizing<String>,
    stop: &AtomicBool,
    rx: &Receiver<Queued>,
    latest: &Mutex<Option<Update>>,
) -> Result<()> {
    let mut ws = open(addr, stop)?;
    let mut session = Session {
        heartbeat: None,
        id: None,
        password: Some(password),
        connected: false,
        output: Output::default(),
    };
    let start = Instant::now();
    let mut ping = start;
    let mut traffic = start;
    let mut count = 0;
    let mut bytes = 0;
    let mut ready = false;
    while !stop.load(Acquire) {
        ensure!(
            ready || start.elapsed() < Duration::from_secs(12),
            "No output received. Check the Remote service and password."
        );
        ensure!(session.heartbeat.is_none_or(|d| ping.elapsed() <= d), BUSY);
        let mut changed = false;
        let mut idle = false;
        // Drain pending host state before considering any queued button.
        for _ in 0..32 {
            if traffic.elapsed() >= Duration::from_secs(1) {
                traffic = Instant::now();
                count = 0;
                bytes = 0;
            }
            match ws.read() {
                Ok(message) => {
                    count += 1;
                    bytes += message.len();
                    ensure!(
                        count <= 384 && bytes <= 16 * SIZE,
                        "Remote traffic limit exceeded"
                    );
                    match message {
                        Message::Text(s) => {
                            if s.as_str() == "2" {
                                ping = Instant::now();
                            }
                            changed |= session.receive(&mut ws, s.as_str(), stop)?;
                        }
                        Message::Ping(_) => flush(&mut ws)?,
                        Message::Pong(_) => {}
                        _ => bail!(CLOSED),
                    }
                }
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                    idle = true;
                    break;
                }
                _ => bail!(CLOSED),
            }
        }
        if changed {
            ready = true;
            *latest.lock().map_err(|_| anyhow::anyhow!(CLOSED))? =
                Some(Ok(session.output.state.clone()));
        }
        if !idle {
            continue;
        }
        if let Ok(q) = rx.try_recv()
            && !stop.load(Acquire)
            && ready
            && q.created.elapsed() < Duration::from_secs(1)
            && let Some((channel, data)) = session.output.command(q.action, q.revision)
        {
            emit(
                &mut ws,
                session.id.as_deref().context(INVALID)?,
                channel,
                data,
            )?;
        }
        thread::sleep(Duration::from_millis(16));
    }
    let _ = ws.close(None);
    Ok(())
}
