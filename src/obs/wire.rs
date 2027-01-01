//! Dedicated worker for one explicit connection. The worker only accepts a
//! pinned socket address, never follows redirects and never reconnects.
use super::protocol::{Command, Engine, State, identified, identify};
use anyhow::{Context, Result, ensure};
use serde_json::Value as V;
use std::{
    io::ErrorKind,
    net::{IpAddr, Shutdown, SocketAddr, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
use tungstenite::{Error, Message, WebSocket, protocol::WebSocketConfig, stream::MaybeTlsStream};
use zeroize::Zeroizing;

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;
type Snapshot = Result<State, String>;
const TIMEOUT: Duration = Duration::from_secs(5);
const LIMIT: usize = 1 << 20;

fn endpoint(text: &str) -> Result<(SocketAddr, String)> {
    let raw = text.trim().strip_suffix('/').unwrap_or(text.trim());
    let tls = raw.starts_with("wss://");
    let authority = raw
        .strip_prefix("wss://")
        .or_else(|| raw.strip_prefix("ws://"))
        .unwrap_or(raw);
    let address = if let Some(port) = authority.strip_prefix("localhost:") {
        SocketAddr::from((
            [127, 0, 0, 1],
            port.parse::<u16>().context("Invalid OBS port")?,
        ))
    } else {
        authority
            .parse::<SocketAddr>()
            .context("Use an IP address and port")?
    };
    let ip = address.ip();
    ensure!(
        address.port() > 0
            && (ip.is_loopback() || tls && matches!(ip,IpAddr::V4(v) if v.is_private())),
        "Use loopback or wss:// with a private IPv4 address"
    );
    let scheme = if tls { "wss" } else { "ws" };
    Ok((address, format!("{scheme}://{address}/")))
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    // Even means read-only. Advancing this generation invalidates commands
    // accepted before the desk was locked, even after an immediate unlock.
    permission: AtomicU64,
    socket: Mutex<Option<TcpStream>>,
    latest: Mutex<Option<Snapshot>>,
}
impl Shared {
    fn publish(&self, state: Snapshot) {
        if let Ok(mut slot) = self.latest.lock() {
            *slot = Some(state);
        }
    }
    fn allows(&self, token: u64) -> bool {
        token % 2 == 1
            && self.permission.load(Ordering::Acquire) == token
            && !self.stopped.load(Ordering::Acquire)
    }
    fn close(&self) {
        if let Ok(mut stream) = self.socket.lock()
            && let Some(s) = stream.take()
        {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
enum Queued {
    Local(u64, Command),
    Api(super::access::Ticket),
}
impl Queued {
    fn allows(&self, shared: &Shared, s: &State) -> bool {
        match self {
            Self::Local(token, _) => shared.allows(*token),
            Self::Api(ticket) => {
                !shared.stopped.load(Ordering::Acquire) && ticket.valid(s, Instant::now())
            }
        }
    }
    fn command(&self) -> Command {
        match self {
            Self::Local(_, cmd) => cmd.clone(),
            Self::Api(ticket) => ticket.command(),
        }
    }
}
pub(super) struct Client {
    shared: Arc<Shared>,
    tx: SyncSender<Queued>,
}
impl Client {
    pub fn connect(endpoint_text: &str, password: Zeroizing<String>) -> Result<Self> {
        ensure!(password.len() <= 4096, "Password too long");
        let (addr, url) = endpoint(endpoint_text)?;
        let shared = Arc::new(Shared::default());
        let thread = shared.clone();
        let (tx, rx) = mpsc::sync_channel(8);
        std::thread::Builder::new()
            .name("freeshow-obs".into())
            .spawn(move || {
                let result = run(&thread, addr, url, password, rx);
                thread.close();
                if let Err(error) = result {
                    thread.publish(Err(error.to_string()));
                }
            })?;
        Ok(Self { shared, tx })
    }
    pub fn permit(&self, on: bool) {
        if (self.shared.permission.load(Ordering::Acquire) % 2 == 1) != on {
            self.shared.permission.fetch_add(1, Ordering::AcqRel);
        }
    }
    pub fn send(&self, command: Command) -> Result<()> {
        let token = self.shared.permission.load(Ordering::Acquire);
        ensure!(self.shared.allows(token), "OBS controls are locked");
        self.tx
            .try_send(Queued::Local(token, command))
            .map_err(|_| anyhow::anyhow!("OBS is busy or disconnected"))
    }
    pub fn send_api(&self, ticket: super::access::Ticket) -> Result<()> {
        ensure!(
            !self.shared.stopped.load(Ordering::Acquire),
            "OBS disconnected"
        );
        self.tx
            .try_send(Queued::Api(ticket))
            .map_err(|_| anyhow::anyhow!("OBS is busy or disconnected"))
    }
    pub fn poll(&self) -> Option<Snapshot> {
        self.shared.latest.lock().ok()?.take()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.close();
    }
}
// A connected OBS server can be silent indefinitely. Poll the actual
// transport without SO_RCVTIMEO: Winsock receive timeouts can leave the
// connection in an indeterminate state and cloned sockets are for shutdown only.
fn nonblocking(ws: &Socket) -> Result<()> {
    let tcp = match ws.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::Rustls(stream) => &stream.sock,
        _ => anyhow::bail!("Unsupported OBS transport"),
    };
    tcp.set_read_timeout(None)?;
    tcp.set_write_timeout(None)?;
    tcp.set_nonblocking(true)?;
    Ok(())
}
// tungstenite buffers a frame after WouldBlock. Flush that same frame;
// resending it could duplicate a scene or recording command.
fn flush(ws: &mut Socket) -> Result<()> {
    let start = Instant::now();
    loop {
        match ws.flush() {
            Ok(()) => return Ok(()),
            Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock && start.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(2));
            }
            _ => anyhow::bail!("Could not flush OBS connection"),
        }
    }
}
fn send(ws: &mut Socket, packet: V) -> Result<()> {
    let text = serde_json::to_string(&packet)?;
    ensure!(text.len() <= 16384, "OBS request too large");
    match ws.send(Message::Text(text.into())) {
        Ok(()) => Ok(()),
        Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => flush(ws),
        _ => anyhow::bail!("Could not send to OBS"),
    }
}
fn read(ws: &mut Socket) -> Result<Option<V>> {
    match ws.read() {
        Ok(Message::Text(text)) => Ok(Some(
            serde_json::from_str(text.as_str()).map_err(|_| anyhow::anyhow!("Invalid OBS JSON"))?,
        )),
        Ok(Message::Ping(_)) => {
            flush(ws)?;
            Ok(None)
        }
        Ok(Message::Pong(_)) => Ok(None),
        Ok(Message::Close(Some(frame))) if u16::from(frame.code) == 4009 => {
            anyhow::bail!("OBS authentication failed. Check the password.")
        }
        Ok(Message::Close(_)) => anyhow::bail!("OBS closed the connection"),
        Err(Error::Io(err)) if err.kind() == ErrorKind::WouldBlock => Ok(None),
        Err(Error::Io(err)) if err.kind() == ErrorKind::TimedOut => {
            anyhow::bail!("OBS handshake timed out")
        }
        _ => anyhow::bail!("OBS connection interrupted or invalid frame"),
    }
}
fn handshake(ws: &mut Socket) -> Result<V> {
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        if let Some(v) = read(ws)? {
            return Ok(v);
        }
    }
    anyhow::bail!("OBS handshake timed out")
}
fn run(
    shared: &Shared,
    addr: SocketAddr,
    url: String,
    password: Zeroizing<String>,
    rx: Receiver<Queued>,
) -> Result<()> {
    if shared.stopped.load(Ordering::Acquire) {
        return Ok(());
    }
    let tcp = TcpStream::connect_timeout(&addr, TIMEOUT)
        .context("Cannot connect. Check the OBS WebSocket server and port.")?;
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.set_write_timeout(Some(TIMEOUT))?;
    {
        let mut slot = shared
            .socket
            .lock()
            .map_err(|_| anyhow::anyhow!("OBS session unavailable"))?;
        if shared.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        *slot = Some(tcp.try_clone()?);
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT))
        .write_buffer_size(0)
        .max_write_buffer_size(65536);
    let (mut ws, _) = tungstenite::client_tls_with_config(url.as_str(), tcp, Some(config), None)
        .map_err(|_| anyhow::anyhow!("OBS WebSocket or certificate negotiation failed"))?;
    let packet = identify(&handshake(&mut ws)?, &password)?;
    drop(password);
    send(&mut ws, packet)?;
    ensure!(
        identified(&handshake(&mut ws)?),
        "OBS did not accept RPC version 1"
    );
    nonblocking(&ws)?;
    let mut engine = Engine::default();
    engine.refresh();
    let mut metrics = Instant::now();
    let mut update = Instant::now();
    let mut dirty = true;
    let mut wake = None;
    while !shared.stopped.load(Ordering::Acquire) {
        // Match permission to the command just dequeued. A previous read of
        // the generation may predate the operator opening the OBS page.
        let mut generation = None;
        if let Some(job) = wake.take().or_else(|| rx.try_recv().ok())
            && job.allows(shared, &engine.state)
        {
            let cmd = job.command();
            generation = Some(job);
            engine.state.note.clear();
            if let Err(e) = engine.command(cmd) {
                engine.state.note = e.to_string();
            }
            dirty = true;
        }
        if metrics.elapsed() >= Duration::from_secs(1) {
            engine.metrics();
            metrics = Instant::now();
        }
        loop {
            let allowed = generation
                .as_ref()
                .is_some_and(|job| job.allows(shared, &engine.state));
            let Some(packet) = engine.next(allowed)? else {
                break;
            };
            send(&mut ws, packet)?;
        }
        let packet = read(&mut ws)?;
        let idle = packet.is_none();
        if let Some(v) = packet {
            engine.receive(&v);
            dirty = true;
        }
        if dirty && update.elapsed() >= Duration::from_millis(50) {
            shared.publish(Ok(engine.state.clone()));
            dirty = false;
            update = Instant::now();
        }
        if idle {
            match rx.recv_timeout(Duration::from_millis(16)) {
                Ok(command) => wake = Some(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "loopback.rs"]
mod tests;
