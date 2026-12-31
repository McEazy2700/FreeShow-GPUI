//! Optional LAN controller. No listener until enabled by the operator.
//! Capabilities are scoped to this session and restricted to transport controls.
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
    Next,
    Previous,
    Clear,
}
pub struct Remote {
    pub url: String,
    pub rx: Receiver<Action>,
    state: Arc<RwLock<String>>,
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
        let state = Arc::new(RwLock::new("{}".to_owned()));
        let snapshot = state.clone();
        std::thread::spawn(move || {
            while matches!(
                stop_rx.recv_timeout(Duration::from_millis(30)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                if let Ok((client, _)) = server.accept() {
                    let _ = respond(client, &token, &snapshot, &tx);
                }
            }
        });
        Ok(Self {
            url,
            rx,
            state,
            _stop: stop,
        })
    }
    pub fn publish(&self, s: &Screen, locked: bool) {
        let snapshot = serde_json::json!({"current":s.current.as_ref().map(|c|&c.text),"next":s.next.as_ref().map(|c|&c.text),"locked":locked,"timer":s.clock()});
        if let Ok(mut value) = self.state.write() {
            *value = snapshot.to_string();
        }
    }
}
fn respond(
    mut client: TcpStream,
    key: &str,
    snapshot: &RwLock<String>,
    tx: &SyncSender<Action>,
) -> std::io::Result<()> {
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
    let data = match (parts.next(), method, parts.next()) {
        (Some(k), "GET", Some("state")) if k == key => {
            snapshot.read().map(|s| s.clone()).unwrap_or_default()
        }
        (Some(k), "POST", Some(command @ ("next" | "previous" | "clear"))) if k == key => {
            let action = match command {
                "next" => Action::Next,
                "previous" => Action::Previous,
                _ => Action::Clear,
            };
            if tx.try_send(action).is_err() {
                status = "429 Too Many Requests";
            }
            "{}".to_owned()
        }
        _ => {
            status = "404 Not Found";
            "{}".to_owned()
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
