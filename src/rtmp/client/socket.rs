use super::{Target, check};
use anyhow::{Context, Result, bail, ensure};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

pub(super) enum Socket {
    Tcp(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

fn addresses(target: &Target, stop: &AtomicBool, until: Instant) -> Result<Vec<SocketAddr>> {
    if let Ok(ip) = target.host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, target.port)]);
    }
    ensure!(
        target.secure,
        "Plaintext requires a private numeric address"
    );
    let host = target.host.clone();
    let port = target.port;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("rtmps-resolver".into())
        .spawn(move || {
            let list = (host.as_str(), port)
                .to_socket_addrs()
                .map(|i| i.take(8).collect::<Vec<_>>())
                .unwrap_or_default();
            let _ = tx.send(list);
        })
        .context("Cannot start RTMPS resolver")?;
    loop {
        check(stop, until)?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(list) => return Ok(list),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => bail!("RTMPS resolver unavailable"),
        }
    }
}

impl Socket {
    pub fn open(target: &Target, stop: &AtomicBool, until: Instant) -> Result<Self> {
        check(stop, until)?;
        let mut socket = None;
        for address in addresses(target, stop, until)? {
            check(stop, until)?;
            if let Ok(s) = TcpStream::connect_timeout(&address, Duration::from_millis(1500)) {
                socket = Some(s);
                break;
            }
        }
        let mut tcp = socket.context("Cannot reach the streaming server")?;
        tcp.set_nodelay(true)?;
        tcp.set_write_timeout(Some(Duration::from_secs(3)))?;
        tcp.set_read_timeout(Some(Duration::from_millis(250)))?;
        if !target.secure {
            return Ok(Self::Tcp(tcp));
        }
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        ensure!(!roots.is_empty(), "System certificate store unavailable");
        #[allow(deprecated)]
        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots)
                .with_no_client_auth();
        let server = target
            .host
            .clone()
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid RTMPS server name"))?;
        let mut tls = ClientConnection::new(Arc::new(config), server)?;
        while tls.is_handshaking() {
            check(stop, until)?;
            match tls.complete_io(&mut tcp) {
                Ok((0, 0)) => bail!("Server closed during TLS setup"),
                Ok(_) => {}
                Err(e) if retry(&e) => {}
                Err(_) => bail!("RTMPS certificate or handshake failed"),
            }
        }
        Ok(Self::Tls(Box::new(StreamOwned::new(tls, tcp))))
    }
    fn tcp(&self) -> &TcpStream {
        match self {
            Self::Tcp(s) => s,
            Self::Tls(io) => &io.sock,
        }
    }
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        let io: &mut dyn Write = match self {
            Self::Tcp(s) => s,
            Self::Tls(t) => t.as_mut(),
        };
        // A slow reader could keep resetting a per-syscall write timeout.
        let until = Instant::now() + Duration::from_secs(4);
        let mut pending = bytes;
        while !pending.is_empty() {
            ensure!(Instant::now() < until, "Streaming server is too slow");
            let n = io
                .write(pending)
                .map_err(|_| anyhow::anyhow!("Streaming server write failed"))?;
            ensure!(n > 0, "Streaming server stopped reading");
            pending = &pending[n..];
        }
        io.flush()
            .map_err(|_| anyhow::anyhow!("Streaming server write failed"))
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let result = match self {
            Self::Tcp(s) => s.read(buf),
            Self::Tls(io) => io.read(buf),
        };
        match result {
            Ok(0) => bail!("Streaming server closed the connection"),
            Ok(n) => Ok(n),
            Err(e) if retry(&e) => Ok(0),
            Err(_) => bail!("Streaming server read failed"),
        }
    }
    pub fn receive(&mut self, buf: &mut [u8], blocking: bool) -> Result<usize> {
        if blocking {
            return self.read(buf);
        }
        self.tcp().set_nonblocking(true)?;
        let n = self.read(buf);
        self.tcp().set_nonblocking(false)?;
        n
    }
    pub fn fill(&mut self, buf: &mut [u8], stop: &AtomicBool, until: Instant) -> Result<()> {
        let mut offset = 0;
        while offset < buf.len() {
            check(stop, until)?;
            offset += self.read(&mut buf[offset..])?;
        }
        Ok(())
    }
}
fn retry(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}
