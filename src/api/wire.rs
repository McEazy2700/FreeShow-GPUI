//! Loopback-only, opt-in WebSockets. Support both direct JSON and the
//! Engine.IO 4 websocket transport used by FreeShow's Socket.IO data event.
//! No polling, browser origins, arbitrary namespaces, callbacks or redirects.
use anyhow::{Result, ensure};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Error, HandshakeError, Message, WebSocket, accept_hdr_with_config,
    handshake::server::{ErrorResponse, Request, Response},
    protocol::WebSocketConfig,
};

const MAX_INPUT: usize = 8192;
const MAX_OUTPUT: usize = 512 * 1024;
const MAX_CLIENTS: usize = 4;
const WAIT: Duration = Duration::from_millis(1200);
const PING: Duration = Duration::from_secs(25);
const AUTH_FIELDS: [&str; 8] = [
    "auth",
    "password",
    "token",
    "key",
    "apiKey",
    "authKey",
    "authorization",
    "x-api-key",
];

pub(super) struct Call {
    pub data: V,
    pub deadline: Instant,
    pub reply: SyncSender<Option<V>>,
}
#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    listening: AtomicBool,
    clients: AtomicUsize,
    sockets: Mutex<Vec<(usize, TcpStream)>>,
}
pub(super) struct Server {
    pub port: u16,
    pub rx: Receiver<Call>,
    shared: Arc<Shared>,
}
impl Server {
    pub fn start(port: u16, password: &str) -> Result<Self> {
        ensure!(
            (12..=256).contains(&password.len()) && !password.chars().any(char::is_control),
            "Use a password of 12 to 256 bytes"
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let (tx, rx) = mpsc::sync_channel(8);
        let shared = Arc::new(Shared::default());
        shared.listening.store(true, Ordering::Release);
        let thread_shared = shared.clone();
        let digest: [u8; 32] = Sha256::digest(password.as_bytes()).into();
        thread::Builder::new()
            .name("freeshow-loopback".into())
            .spawn(move || {
                accept(listener, &thread_shared, tx, digest);
                thread_shared.listening.store(false, Ordering::Release);
            })?;
        Ok(Self { port, rx, shared })
    }
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::Acquire)
    }
    pub fn listening(&self) -> bool {
        self.shared.listening.load(Ordering::Acquire)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        if let Ok(sockets) = self.shared.sockets.lock() {
            for (_, socket) in sockets.iter() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}
struct Connection(usize, Arc<Shared>);
impl Drop for Connection {
    fn drop(&mut self) {
        if let Ok(mut clients) = self.1.sockets.lock() {
            clients.retain(|(id, _)| *id != self.0);
        }
    }
}
struct Authenticated(Arc<Shared>);
impl Drop for Authenticated {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept(listener: TcpListener, shared: &Arc<Shared>, tx: SyncSender<Call>, digest: [u8; 32]) {
    let mut id = 0usize;
    while !shared.stopped.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((socket, addr)) if addr.ip().is_loopback() => {
                if let (Ok(clone), Ok(mut sockets)) = (socket.try_clone(), shared.sockets.lock())
                    && sockets.len() < MAX_CLIENTS
                    && !shared.stopped.load(Ordering::Acquire)
                {
                    id = id.wrapping_add(1);
                    sockets.push((id, clone));
                    drop(sockets);
                    let guard = Connection(id, shared.clone());
                    let sender = tx.clone();
                    let _ =
                        thread::Builder::new()
                            .name("freeshow-client".into())
                            .spawn(move || {
                                let _ = serve(socket, &guard.1, &sender, &digest);
                            });
                }
                // Even invalid clients consume a connection slot and time.
                thread::sleep(Duration::from_millis(32));
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(16)),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
fn matches(raw: &str, digest: &[u8; 32]) -> bool {
    let token = raw
        .split_once(' ')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, value)| value)
        .unwrap_or(raw);
    let candidate: [u8; 32] = Sha256::digest(token.trim()).into();
    &candidate == digest
}
fn auth(data: &V, digest: &[u8; 32]) -> bool {
    AUTH_FIELDS
        .iter()
        .any(|k| data[*k].as_str().is_some_and(|s| matches(s, digest)))
}

fn upgrade(socket: TcpStream, digest: &[u8; 32]) -> Result<(WebSocket<TcpStream>, bool, bool)> {
    socket.set_nonblocking(true)?;
    socket.set_nodelay(true)?;
    let addr = socket.local_addr()?;
    let mut socket_io = false;
    let mut authenticated = false;
    let config = WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_OUTPUT + 4096)
        .max_message_size(Some(MAX_INPUT))
        .max_frame_size(Some(MAX_INPUT));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut handshake = accept_hdr_with_config(
        socket,
        |request: &Request, response: Response| {
            let h = request.headers();
            let uri = request.uri();
            let pairs = uri
                .query()
                .unwrap_or_default()
                .split('&')
                .collect::<Vec<_>>();
            socket_io = matches!(uri.path(), "/socket.io/" | "/socket.io")
                && pairs.contains(&"EIO=4")
                && pairs.contains(&"transport=websocket");
            let host = h
                .get("host")
                .and_then(|s| s.to_str().ok())
                .unwrap_or_default();
            if h.contains_key("origin")
                || (!socket_io && uri.path() != "/")
                || !(host == addr.to_string() || host == format!("localhost:{}", addr.port()))
            {
                let mut error = ErrorResponse::new(Some("Local native clients only".into()));
                *error.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                return Err(error);
            }
            authenticated = ["authorization", "x-api-key"].iter().any(|k| {
                h.get(*k)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|s| matches(s, digest))
            });
            Ok(response)
        },
        Some(config),
    );
    let mut ws = loop {
        match handshake {
            Ok(ws) => break ws,
            Err(HandshakeError::Interrupted(mid)) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(4));
                handshake = mid.handshake();
            }
            _ => anyhow::bail!("Upgrade refused"),
        }
    };
    ws.get_mut().set_nonblocking(false)?;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(100)))?;
    ws.get_mut()
        .set_write_timeout(Some(Duration::from_millis(450)))?;
    Ok((ws, socket_io, authenticated))
}

fn payload(text: &str, socket_io: bool) -> Result<V> {
    if !socket_io {
        return Ok(serde_json::from_str(text)?);
    }
    let packet = text
        .strip_prefix("42")
        .ok_or_else(|| anyhow::anyhow!("Expected data event"))?;
    let mut frame: V = serde_json::from_str(packet)?;
    ensure!(frame[0] == "data", "Expected data event");
    if let Some(encoded) = frame[1].as_str() {
        return Ok(serde_json::from_str(encoded)?);
    }
    ensure!(frame[1].is_object(), "Invalid event");
    Ok(frame[1].take())
}
fn reply(ws: &mut WebSocket<TcpStream>, socket_io: bool, v: V) -> Result<()> {
    let text = if socket_io {
        format!("42{}", json!(["data", v]))
    } else {
        v.to_string()
    };
    ensure!(text.len() <= MAX_OUTPUT, "Response too large");
    ws.send(Message::text(text))?;
    Ok(())
}
fn serve(
    socket: TcpStream,
    shared: &Arc<Shared>,
    tx: &SyncSender<Call>,
    digest: &[u8; 32],
) -> Result<()> {
    let (mut ws, socket_io, mut authorized) = upgrade(socket, digest)?;
    let mut session = None;
    let mut connected = !socket_io;
    let mut last_ping = Instant::now();
    let mut last_activity = last_ping;
    let mut rate_start = last_ping;
    let mut requests = 0u32;
    let mut pong = true;
    let deadline = last_ping + Duration::from_secs(6);
    if socket_io {
        let open = json!({"sid":crate::id(),"upgrades":[],"pingInterval":25000,"pingTimeout":20000,"maxPayload":MAX_INPUT});
        ws.send(Message::text(format!("0{open}")))?;
    }
    while !shared.stopped.load(Ordering::Acquire) {
        if authorized && connected && session.is_none() {
            shared.clients.fetch_add(1, Ordering::AcqRel);
            session = Some(Authenticated(shared.clone()));
        }
        if (!authorized || !connected) && Instant::now() >= deadline {
            break;
        }
        if socket_io && connected && last_ping.elapsed() >= PING {
            ws.send(Message::text("2"))?;
            last_ping = Instant::now();
            pong = false;
        }
        if !pong && last_ping.elapsed() >= Duration::from_secs(20) {
            break;
        }
        if !socket_io && last_activity.elapsed() >= Duration::from_secs(300) {
            break;
        }
        let frame = match ws.read() {
            Ok(frame) => frame,
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                continue;
            }
            Err(_) => break,
        };
        if rate_start.elapsed() >= Duration::from_secs(1) {
            rate_start = Instant::now();
            requests = 0
        }
        requests += 1;
        if requests > 40 {
            break;
        }
        last_activity = Instant::now();
        let text = match frame {
            Message::Text(s) => s,
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => break,
        };
        if socket_io {
            if text.as_str() == "3" {
                pong = true;
                continue;
            }
            if text.as_str() == "41" || text.as_str() == "1" {
                break;
            }
            if !connected {
                let Some(body) = text.strip_prefix("40") else {
                    break;
                };
                if !body.is_empty() {
                    authorized |= auth(&serde_json::from_str(body)?, digest)
                }
                connected = true;
                ws.send(Message::text(format!("40{}", json!({"sid":crate::id()}))))?;
                continue;
            }
        }
        let mut data = payload(&text, socket_io)?;
        ensure!(data.is_object(), "Invalid request");
        if !authorized && !auth(&data, digest) {
            reply(
                &mut ws,
                socket_io,
                json!({"status":401,"error":"Unauthorized"}),
            )?;
            break;
        }
        authorized = true;
        if let Some(obj) = data.as_object_mut() {
            for key in AUTH_FIELDS {
                obj.remove(key);
            }
            obj.remove("returnId");
        }
        // At most one outstanding request per client, expired requests may
        // never drain into a later service or be performed after a UI stall.
        let (response, rx) = mpsc::sync_channel(1);
        let call = Call {
            data,
            deadline: Instant::now() + WAIT,
            reply: response,
        };
        if tx.try_send(call).is_err() {
            break;
        }
        let Ok(answer) = rx.recv_timeout(WAIT) else {
            break;
        };
        if shared.stopped.load(Ordering::Acquire) {
            break;
        }
        if let Some(v) = answer {
            reply(&mut ws, socket_io, v)?
        }
    }
    let _ = ws.close(None);
    Ok(())
}
