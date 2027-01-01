//! Loopback-only, opt-in WebSockets. Support both direct JSON and the
//! Engine.IO 4 websocket transport used by FreeShow's Socket.IO data event.
//! No polling, browser origins, arbitrary namespaces, callbacks or redirects.
#[path = "chat_bus.rs"]
mod chat_bus;
use chat_bus::Authenticated;
pub(super) use chat_bus::{Delivery, Event, Waiter};
#[path = "remote_event.rs"]
mod remote_event;
#[path = "rest.rs"]
mod rest;
#[path = "subscription.rs"]
mod subscription;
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
    pub chat_waiter: Option<Waiter>,
    pub deadline: Instant,
    pub reply: SyncSender<Option<V>>,
}
impl Call {
    pub(super) fn queued_at(&self) -> Instant {
        self.deadline - WAIT
    }
}
#[derive(Default)]
struct Shared {
    chat: chat_bus::Bus,
    rest_chat_busy: AtomicBool,
    stopped: AtomicBool,
    listening: AtomicBool,
    clients: AtomicUsize,
    sockets: Mutex<Vec<(usize, TcpStream)>>,
}
pub(super) struct Server {
    pub port: u16,
    pub rest_port: Option<u16>,
    pub rx: Receiver<Call>,
    shared: Arc<Shared>,
}
impl Server {
    pub fn start(port: u16, password: &str) -> Result<Self> {
        Self::bind(port, password, false)
    }
    pub fn with_rest(port: u16, password: &str) -> Result<Self> {
        Self::bind(port, password, true)
    }
    fn bind(port: u16, password: &str, enable_rest: bool) -> Result<Self> {
        ensure!(
            (12..=256).contains(&password.len()) && !password.chars().any(char::is_control),
            "Use a password of 12 to 256 bytes"
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let rest = if enable_rest {
            let second = if port == 0 {
                0
            } else {
                port.checked_add(1).ok_or_else(|| {
                    anyhow::anyhow!("Choose a WebSocket port below 65535 for REST")
                })?
            };
            let server = TcpListener::bind((Ipv4Addr::LOCALHOST, second))?;
            server.set_nonblocking(true)?;
            Some(server)
        } else {
            None
        };
        let rest_port = rest
            .as_ref()
            .map(|s| s.local_addr().map(|a| a.port()))
            .transpose()?;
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
                accept(listener, rest, &thread_shared, tx, digest);
                thread_shared.listening.store(false, Ordering::Release);
            })?;
        Ok(Self {
            port,
            rest_port,
            rx,
            shared,
        })
    }
    pub fn publish(&self, event: Event) -> Delivery {
        self.shared.chat.broadcast(event)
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
#[derive(Clone, Copy)]
enum Transport {
    WebSocket,
    SharedPort,
    Rest,
}

fn accept(
    listener: TcpListener,
    rest: Option<TcpListener>,
    shared: &Arc<Shared>,
    tx: SyncSender<Call>,
    digest: [u8; 32],
) {
    let primary = if rest.is_some() {
        Transport::SharedPort
    } else {
        Transport::WebSocket
    };
    let mut listeners = vec![(listener, primary)];
    if let Some(listener) = rest {
        listeners.push((listener, Transport::Rest));
    }
    let mut id = 0usize;
    while !shared.stopped.load(Ordering::Acquire) {
        let mut active = false;
        for (listener, mode) in &listeners {
            let (socket, addr) = match listener.accept() {
                Ok(client) => client,
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::WouldBlock
                            | ErrorKind::Interrupted
                            | ErrorKind::ConnectionAborted
                            | ErrorKind::ConnectionReset
                    ) =>
                {
                    continue;
                }
                Err(_) => return,
            };
            active = true;
            // Winsock inherits nonblocking mode from the listener. REST
            // reads and the shared-port HTTP peek need blocking I/O with
            // deadlines, even when the client splits the body across packets.
            // WebSocket upgrade enables nonblocking mode again after routing.
            if !addr.ip().is_loopback() || socket.set_nonblocking(false).is_err() {
                continue;
            }
            let (Ok(clone), Ok(mut sockets)) = (socket.try_clone(), shared.sockets.lock()) else {
                continue;
            };
            if sockets.len() >= MAX_CLIENTS || shared.stopped.load(Ordering::Acquire) {
                continue;
            }
            id = id.wrapping_add(1);
            sockets.push((id, clone));
            drop(sockets);
            let guard = Connection(id, shared.clone());
            let sender = tx.clone();
            let mode = *mode;
            let _ = thread::Builder::new()
                .name("freeshow-client".into())
                .spawn(move || {
                    let ws = match mode {
                        Transport::WebSocket => true,
                        Transport::Rest => false,
                        Transport::SharedPort => match rest::websocket(&socket) {
                            Ok(ws) => ws,
                            Err(_) => return,
                        },
                    };
                    if ws {
                        let _ = serve(socket, guard.0, &guard.1, &sender, &digest);
                    } else {
                        rest::serve(socket, &guard.1, &sender, &digest);
                    }
                });
        }
        // Even invalid clients consume a connection slot and time.
        thread::sleep(Duration::from_millis(if active { 32 } else { 16 }));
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
// In the upstream editing protocol "key" is an operation or property name.
// It must never double as authentication or carry a password into the desk.
fn property(data: &V) -> bool {
    matches!(
        data["action"].as_str(),
        Some("change_variable" | "edit_timer")
    )
}

fn public_field(data: &V) -> bool {
    match data["key"].as_str() {
        Some(name) if data["action"] == "change_variable" => matches!(
            name,
            "value" | "number" | "text" | "enabled" | "increment" | "decrement" | "reset"
        ),
        Some(name) if data["action"] == "edit_timer" => matches!(
            name,
            "name"
                | "start"
                | "end"
                | "showHours"
                | "overflow"
                | "warn"
                | "warnOffset"
                | "warnFlash"
                | "viewType"
                | "time"
                | "event"
                | "warnColor"
                | "overflowColor"
        ),
        _ => false,
    }
}
fn auth(data: &V, digest: &[u8; 32]) -> bool {
    AUTH_FIELDS
        .iter()
        .filter(|&&k| k != "key" || !property(data))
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
    // The handshake already uses nonblocking I/O. Keep the socket
    // nonblocking instead of repeatedly timing out a live Winsock stream.
    ws.get_mut().set_read_timeout(None)?;
    Ok((ws, socket_io, authenticated))
}

enum Payload {
    Api(V),
    Remote(V),
}
fn payload(text: &str, socket_io: bool) -> Result<Payload> {
    if !socket_io {
        return Ok(Payload::Api(serde_json::from_str(text)?));
    }
    let packet = text
        .strip_prefix("42")
        .ok_or_else(|| anyhow::anyhow!("Expected data event"))?;
    let mut frame: V = serde_json::from_str(packet)?;
    if frame[0] == "REMOTE" {
        ensure!(
            frame.as_array().is_some_and(|a| a.len() == 2) && frame[1].is_object(),
            "Invalid REMOTE event"
        );
        return Ok(Payload::Remote(frame[1].take()));
    }
    ensure!(frame[0] == "data", "Expected data event");
    if let Some(encoded) = frame[1].as_str() {
        return Ok(Payload::Api(serde_json::from_str(encoded)?));
    }
    ensure!(frame[1].is_object(), "Invalid event");
    Ok(Payload::Api(frame[1].take()))
}
fn send(ws: &mut WebSocket<TcpStream>, text: impl Into<String>) -> Result<()> {
    // tungstenite retains any partial write. Never enqueue the same packet twice.
    let start = Instant::now();
    let text: String = text.into();
    let mut result = ws.send(Message::text(text));
    loop {
        match result {
            Ok(()) => return Ok(()),
            Err(Error::Io(e))
                if e.kind() == ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_millis(600) =>
            {
                thread::sleep(Duration::from_millis(3));
                result = ws.flush();
            }
            Err(e) => return Err(e.into()),
        }
    }
}
fn exchange(shared: &Shared, tx: &SyncSender<Call>, data: V) -> Result<Option<V>> {
    request(shared, tx, data, None)
}
fn request(
    shared: &Shared,
    tx: &SyncSender<Call>,
    mut data: V,
    chat_waiter: Option<Waiter>,
) -> Result<Option<V>> {
    ensure!(!shared.stopped.load(Ordering::Acquire), "Session ended");
    let keep = property(&data) && data.get("key").is_some();
    if keep && !public_field(&data) {
        return Ok(Some(json!({"status":400,"error":"Unknown property"})));
    }
    if let Some(obj) = data.as_object_mut() {
        for key in AUTH_FIELDS {
            if keep && key == "key" {
                continue;
            }
            obj.remove(key);
        }
        obj.remove("returnId");
    }
    // One outstanding request per client. Expired requests never spill into
    // a later service or execute after an operator UI stall.
    let (response, rx) = mpsc::sync_channel(1);
    tx.try_send(Call {
        data,
        chat_waiter,
        deadline: Instant::now() + WAIT,
        reply: response,
    })
    .map_err(|_| anyhow::anyhow!("API busy"))?;
    let result = rx.recv_timeout(WAIT)?;
    ensure!(!shared.stopped.load(Ordering::Acquire), "Session ended");
    Ok(result)
}
fn reply(ws: &mut WebSocket<TcpStream>, socket_io: bool, v: V) -> Result<()> {
    let text = if socket_io {
        format!("42{}", json!(["data", v]))
    } else {
        v.to_string()
    };
    ensure!(text.len() <= MAX_OUTPUT, "Response too large");
    send(ws, text)?;
    Ok(())
}
fn serve(
    socket: TcpStream,
    peer: usize,
    shared: &Arc<Shared>,
    tx: &SyncSender<Call>,
    digest: &[u8; 32],
) -> Result<()> {
    let (mut ws, socket_io, mut authorized) = upgrade(socket, digest)?;
    let mut session = None;
    let mut watch = subscription::Watch::default();
    let mut remote = remote_event::Remote::new();
    let mut connected = !socket_io;
    let mut last_ping = Instant::now();
    let mut last_activity = last_ping;
    let mut rate_start = last_ping;
    let mut requests = 0u32;
    let mut pong = true;
    let deadline = last_ping + Duration::from_secs(6);
    if socket_io {
        let open = json!({"sid":crate::id(),"upgrades":[],"pingInterval":25000,"pingTimeout":20000,"maxPayload":MAX_INPUT});
        send(&mut ws, format!("0{open}"))?;
    }
    while !shared.stopped.load(Ordering::Acquire) {
        if authorized && connected && session.is_none() {
            session = Some(Authenticated::register(peer, shared)?);
        }
        if let Some(client) = &session
            && let Ok(event) = client.events.try_recv()
        {
            send(&mut ws, event.encode(socket_io))?;
        }
        if (!authorized && !remote.active() || !connected) && Instant::now() >= deadline {
            break;
        }
        if socket_io && connected && last_ping.elapsed() >= PING {
            send(&mut ws, "2")?;
            last_ping = Instant::now();
            pong = false;
        }
        if !pong && last_ping.elapsed() >= Duration::from_secs(20) {
            break;
        }
        if !socket_io && last_activity.elapsed() >= Duration::from_secs(300) {
            break;
        }
        if authorized
            && connected
            && let Some(event) = watch.poll(Instant::now(), |query| {
                exchange(shared, tx, json!({"action":query}))
            })?
        {
            reply(&mut ws, socket_io, event)?;
        }
        remote.poll(&mut ws, shared, tx)?;
        let frame = match ws.read() {
            Ok(frame) => frame,
            Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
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
                send(&mut ws, format!("40{}", json!({"sid":remote.sid()})))?;
                continue;
            }
        }
        let data = match payload(&text, socket_io)? {
            Payload::Remote(packet) => {
                ensure!(!authorized, "Use a separate Remote connection");
                remote.handle(packet, &mut ws, shared, tx, digest)?;
                continue;
            }
            Payload::Api(data) => {
                ensure!(!remote.active(), "Use a separate API connection");
                data
            }
        };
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
        if session.is_none() {
            session = Some(Authenticated::register(peer, shared)?);
        }
        if matches!(data["action"].as_str(), Some("subscribe" | "unsubscribe")) {
            let ack = watch
                .configure(&data, Instant::now())
                .unwrap_or_else(|_| json!({"status":400,"error":"Invalid subscription"}));
            reply(&mut ws, socket_io, ack)?;
            continue;
        }
        let answer = exchange(shared, tx, data)?;
        if let Some(v) = answer {
            reply(&mut ws, socket_io, v)?
        }
    }
    let _ = ws.close(None);
    Ok(())
}
