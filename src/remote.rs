//! Optional LAN controller. No listener until enabled by the operator.
//! Capabilities are scoped to this session and restricted to transport controls.
pub(crate) mod navigator;
use super::{Screen, id};
use std::{
    io::{Read, Write},
    net::{IpAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, RwLock,
        mpsc::{self, Receiver, SyncSender},
    },
    time::Duration,
};
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Take(u64, usize),
    First,
    Last,
    Text,
    Next,
    Previous,
    PreviousGroup,
    NextGroup,
    Background,
    Clear,
}
// A video can trigger several dozen presenter updates per second. Share
// immutable text handles and serialize only when a controller requests it.
// Never hold this lock during encoding or a socket write.
#[derive(Default, Clone, serde::Serialize)]
struct Snapshot {
    navigator: Option<u64>,
    current: Option<gpui::SharedString>,
    next: Option<gpui::SharedString>,
    group: Option<String>,
    next_group: Option<String>,
    slide: Option<usize>,
    timer: String,
    locked: bool,
    text_hidden: bool,
    background_hidden: bool,
}
pub struct Remote {
    navigator: navigator::Navigator,
    pub url: String,
    pub rx: Receiver<Action>,
    state: Arc<RwLock<Snapshot>>,
    _stop: mpsc::Sender<()>,
}
impl Remote {
    pub fn start() -> std::io::Result<Self> {
        // Selecting the interface with a UDP connect sends no data.
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.connect("192.0.2.1:80")?;
        let ip = socket.local_addr()?.ip();
        if !matches!(ip,IpAddr::V4(v) if v.is_private()||v.is_loopback()) {
            return Err(std::io::Error::other(
                "Use a private network for the remote",
            ));
        }
        Self::bind(ip)
    }
    pub(super) fn bind(ip: IpAddr) -> std::io::Result<Self> {
        let server = TcpListener::bind((ip, 0))?;
        let token = id();
        let url = format!("http://{}/{}", server.local_addr()?, token);
        server.set_nonblocking(true)?;
        let (tx, rx) = mpsc::sync_channel(8);
        let (stop, stop_rx) = mpsc::channel();
        let state = Arc::new(RwLock::new(Snapshot::default()));
        let navigator = navigator::Navigator::default();
        let shared = navigator.clone();
        let snapshot = state.clone();
        std::thread::spawn(move || {
            while matches!(
                stop_rx.recv_timeout(Duration::from_millis(30)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                if let Ok((client, _)) = server.accept() {
                    let _ = respond(client, &token, &snapshot, &tx, &shared);
                }
            }
        });
        Ok(Self {
            navigator,
            url,
            rx,
            state,
            _stop: stop,
        })
    }
    pub fn publish(&self, s: &Screen, locked: bool) {
        let snapshot = Snapshot {
            navigator: self.navigator.revision(),
            current: s.current.as_ref().map(|c| c.text.clone()),
            next: s.next.as_ref().map(|c| c.text.clone()),
            group: s.current.as_ref().map(|c| c.group.clone()),
            next_group: s.next.as_ref().map(|c| c.group.clone()),
            slide: s.position.as_ref().map(|(_, i)| i.saturating_add(1)),
            timer: s.clock(),
            locked,
            text_hidden: s.hide_text,
            background_hidden: s.hide_bg,
        };
        if let Ok(mut value) = self.state.write() {
            // On a lock boundary discard pending presses while the request
            // worker cannot enqueue new ones. They must not fire at unlock.
            if locked || value.locked {
                for _ in self.rx.try_iter() {}
            }
            *value = snapshot;
        }
    }
}
fn respond(
    mut client: TcpStream,
    key: &str,
    snapshot: &RwLock<Snapshot>,
    tx: &SyncSender<Action>,
    navigator: &navigator::Navigator,
) -> std::io::Result<()> {
    client.set_nonblocking(false)?;
    client.set_read_timeout(Some(Duration::from_millis(600)))?;
    client.set_write_timeout(Some(Duration::from_millis(600)))?;
    // Wait for a complete HTTP header even if TCP splits a request.
    let mut request = [0; 4096];
    let mut size = 0;
    let deadline = std::time::Instant::now() + Duration::from_millis(600);
    while !request[..size].windows(4).any(|part| part == b"\r\n\r\n") {
        if size == request.len() || std::time::Instant::now() >= deadline {
            return Ok(());
        }
        let n = client.read(&mut request[size..])?;
        if n == 0 {
            return Ok(());
        }
        size += n;
    }
    let first = std::str::from_utf8(&request[..size])
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("");
    let mut fields = first.split_ascii_whitespace();
    let method = fields.next().unwrap_or("");
    let mut parts = fields
        .next()
        .unwrap_or("")
        .trim_start_matches('/')
        .split('/');
    let mut status = "200 OK";
    let data: Arc<str> = match (parts.next(), method, parts.next(), parts.next()) {
        (Some(k), "GET", Some("list"), Some(rev)) if k == key && parts.next().is_none() => rev
            .parse()
            .ok()
            .and_then(|r| navigator.fetch(r))
            .unwrap_or_else(|| "[]".into()),
        (Some(k), "POST", Some("take"), Some(rev)) if k == key => {
            let target = rev
                .parse::<u64>()
                .ok()
                .zip(parts.next().and_then(|v| v.parse::<usize>().ok()));
            let state = snapshot
                .read()
                .map_err(|_| std::io::Error::other("Remote unavailable"))?;
            if state.locked {
                status = "423 Locked";
            } else if let Some((version, index)) = target
                && parts.next().is_none()
                && index < 5000
                && navigator.revision() == Some(version)
            {
                if tx.try_send(Action::Take(version, index)).is_err() {
                    status = "429 Too Many Requests";
                }
            } else {
                status = "409 Stale slide list";
            }
            "{}".into()
        }
        (Some(k), "GET", Some("state"), None) if k == key => {
            let copy = snapshot
                .read()
                .map_err(|_| std::io::Error::other("Remote unavailable"))?
                .clone();
            serde_json::to_string(&copy)?.into()
        }
        (
            Some(k),
            "POST",
            Some(
                command @ ("first" | "last" | "text" | "next" | "previous" | "previous-group"
                | "next-group" | "background" | "clear"),
            ),
            None,
        ) if k == key => {
            let action = match command {
                "first" => Action::First,
                "last" => Action::Last,
                "text" => Action::Text,
                "next" => Action::Next,
                "previous-group" => Action::PreviousGroup,
                "next-group" => Action::NextGroup,
                "background" => Action::Background,
                "previous" => Action::Previous,
                _ => Action::Clear,
            };
            let state = snapshot
                .read()
                .map_err(|_| std::io::Error::other("Remote unavailable"))?;
            if state.locked {
                status = "423 Locked";
            } else if tx.try_send(action).is_err() {
                status = "429 Too Many Requests";
            }
            "{}".into()
        }
        _ => {
            status = "404 Not Found";
            "{}".into()
        }
    };
    write!(
        client,
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",
        data.len()
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_header_and_lock_boundary_cannot_replay_commands() {
        let server = Remote::bind("127.0.0.1".parse().unwrap()).unwrap();
        let (host, key) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        for locked in [false, true] {
            server.publish(&Screen::default(), locked);
            let mut stream = TcpStream::connect(host).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            write!(stream, "POST /{key}/text HTTP/1.1\r\n").unwrap();
            std::thread::sleep(Duration::from_millis(75));
            write!(stream, "Host: {host}\r\n\r\n").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with(if locked {
                "HTTP/1.1 423"
            } else {
                "HTTP/1.1 200"
            }));
        }
        server.publish(&Screen::default(), false);
        assert!(server.rx.try_recv().is_err());
    }
    #[test]
    fn remote_requires_session_key_and_post() {
        let server = Remote::bind("127.0.0.1".parse().unwrap()).unwrap();
        let (host, key) = server
            .url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        for (method, token, status) in [
            ("GET", key, "404"),
            ("POST", "wrong", "404"),
            ("POST", key, "200"),
        ] {
            let mut stream = TcpStream::connect(host).unwrap();
            write!(
                stream,
                "{method} /{token}/next HTTP/1.1\r\nHost: {host}\r\n\r\n"
            )
            .unwrap();
            let mut buf = String::new();
            stream.read_to_string(&mut buf).unwrap();
            assert!(buf.starts_with(&format!("HTTP/1.1 {status}")));
        }
        assert_eq!(server.rx.try_recv(), Ok(Action::Next));
        assert!(server.rx.try_recv().is_err());
    }
}
