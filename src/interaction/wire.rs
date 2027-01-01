//! Optional native audience transport. One length-prefixed JSON exchange
//! per TCP connection on trusted private IPv4 networks, or local loopback.
//! This is plaintext. Invitations grant participation only. No DNS, HTTP,
//! redirects, application commands or control-remote credentials.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};

const PREFIX: &str = "FS1-";
const MAX_REQUEST: usize = 16 * 1024;
const MAX_REPLY: usize = 256 * 1024;
const MAX_CLIENTS: usize = 32;
const BATCH: usize = 8;
const SERVER_TIMEOUT: Duration = Duration::from_millis(1800);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Request {
    Join(String),
    Poll,
    Answer(u64, Value),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    session: String,
    participant: String,
    request: Request,
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Data(Value),
    Rejected(String),
}

fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    // Only the OS-backed RNG is used here, never the TLS algorithm list.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    provider
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Cannot create a private session identifier"))?;
    Ok(hex::encode(bytes))
}
fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn local(ip: IpAddr) -> bool {
    matches!(ip,IpAddr::V4(v) if v.is_private()||v.is_loopback())
}

// Reject oversized messages before allocating their full serialization.
struct Frame {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for Frame {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > self.limit - self.bytes.len() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Audience message exceeds size limit",
            ));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn encode(value: &impl Serialize, limit: usize) -> Result<Vec<u8>> {
    let mut frame = Frame {
        bytes: vec![0; 4],
        limit: limit + 4,
    };
    serde_json::to_writer(&mut frame, value)?;
    let n = (frame.bytes.len() - 4) as u32;
    frame.bytes[..4].copy_from_slice(&n.to_be_bytes());
    Ok(frame.bytes)
}
fn size(header: &[u8], limit: usize) -> Result<usize> {
    let n = u32::from_be_bytes(header.try_into()?) as usize;
    ensure!((1..=limit).contains(&n), "Invalid audience message length");
    Ok(n)
}

#[derive(Clone)]
pub(super) struct Peer {
    address: SocketAddrV4,
    session: String,
    participant: String,
}
impl Peer {
    pub(super) fn parse(invite: &str) -> Result<Self> {
        let invite = invite.trim();
        ensure!(invite.len() <= 96, "Invalid audience invitation");
        let (addr, session) = invite
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once('/'))
            .context("Paste an audience invitation from the operator")?;
        let address = addr
            .parse::<SocketAddrV4>()
            .context("Invalid local address")?;
        ensure!(
            local(IpAddr::V4(*address.ip())) && address.port() != 0,
            "Use a private IPv4 audience session"
        );
        ensure!(valid_id(session), "Invalid audience invitation");
        Ok(Self {
            address,
            session: session.into(),
            participant: random_id()?,
        })
    }
    pub(super) fn destination(&self) -> String {
        self.address.to_string()
    }

    // Called on the native client's background worker only. Refresh each
    // timeout from one absolute deadline so trickle reads cannot extend it.
    pub(super) fn send(&self, request: Request) -> Result<Value> {
        let frame = encode(
            &Packet {
                session: self.session.clone(),
                participant: self.participant.clone(),
                request,
            },
            MAX_REQUEST,
        )?;
        let deadline = Instant::now() + CLIENT_TIMEOUT;
        let mut stream =
            TcpStream::connect_timeout(&SocketAddr::V4(self.address), Duration::from_millis(800))
                .context("Cannot reach the audience session")?;
        let remaining = || {
            deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .context("Audience session timed out")
        };
        let mut out = frame.as_slice();
        while !out.is_empty() {
            stream.set_write_timeout(Some(remaining()?))?;
            let n = stream.write(out)?;
            ensure!(n > 0, "Audience connection closed");
            out = &out[n..];
        }
        let mut read = |mut data: &mut [u8]| -> Result<()> {
            while !data.is_empty() {
                stream.set_read_timeout(Some(remaining()?))?;
                let n = stream.read(data)?;
                ensure!(n > 0, "Audience session closed");
                data = &mut data[n..];
            }
            Ok(())
        };
        let mut header = [0; 4];
        read(&mut header)?;
        let mut bytes = vec![0; size(&header, MAX_REPLY)?];
        read(&mut bytes)?;
        match serde_json::from_slice(&bytes).context("Invalid audience reply")? {
            Reply::Data(data) => Ok(data),
            Reply::Rejected(error) => {
                anyhow::bail!("{}", error.chars().take(256).collect::<String>())
            }
        }
    }
}

struct Call {
    participant: String,
    request: Request,
    expires: Instant,
    cancelled: Arc<AtomicBool>,
    reply: SyncSender<Reply>,
}
enum Phase {
    Reading(Vec<u8>),
    Pending(Receiver<Reply>),
    Writing(Vec<u8>, usize),
}

struct Connection {
    socket: TcpStream,
    expires: Instant,
    cancelled: Arc<AtomicBool>,
    phase: Phase,
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Connection {
    fn accept(socket: TcpStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            expires: Instant::now() + SERVER_TIMEOUT,
            cancelled: Arc::new(AtomicBool::new(false)),
            phase: Phase::Reading(Vec::new()),
        })
    }

    // One bounded unit of work per peer. A slow or abandoned client cannot
    // hold up the listener, other participants or the GPUI event loop.
    fn poll(&mut self, session: &str, calls: &SyncSender<Call>) -> Result<bool> {
        if Instant::now() >= self.expires {
            return Ok(false);
        }
        match &mut self.phase {
            Phase::Reading(bytes) => {
                let mut chunk = [0; 4096];
                match self.socket.read(&mut chunk) {
                    Ok(0) => return Ok(false),
                    Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(true),
                    Err(_) => return Ok(false),
                }
                if bytes.len() < 4 {
                    return Ok(true);
                }
                let expected = size(&bytes[..4], MAX_REQUEST)? + 4;
                if bytes.len() < expected {
                    return Ok(true);
                }
                ensure!(bytes.len() == expected, "Only one message per connection");
                let packet: Packet = serde_json::from_slice(&bytes[4..])?;
                if packet.session != session || !valid_id(&packet.participant) {
                    self.phase = Phase::Writing(
                        encode(
                            &Reply::Rejected("Invalid audience invitation".into()),
                            MAX_REPLY,
                        )?,
                        0,
                    );
                    return Ok(true);
                }
                let (reply, rx) = mpsc::sync_channel(1);
                let call = Call {
                    participant: packet.participant,
                    request: packet.request,
                    expires: self.expires,
                    cancelled: self.cancelled.clone(),
                    reply,
                };
                if calls.try_send(call).is_err() {
                    return Ok(false);
                }
                self.phase = Phase::Pending(rx);
            }
            Phase::Pending(rx) => {
                match self.socket.peek(&mut [0; 1]) {
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    _ => return Ok(false),
                }
                match rx.try_recv() {
                    Ok(reply) => {
                        let data = encode(&reply, MAX_REPLY).or_else(|_| {
                            encode(
                                &Reply::Rejected("Audience response too large".into()),
                                MAX_REPLY,
                            )
                        })?;
                        self.phase = Phase::Writing(data, 0);
                    }
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => return Ok(false),
                }
            }
            Phase::Writing(bytes, offset) => {
                match self.socket.write(&bytes[*offset..]) {
                    Ok(0) => return Ok(false),
                    Ok(n) => *offset += n,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(_) => return Ok(false),
                }
                return Ok(*offset < bytes.len());
            }
        }
        Ok(true)
    }
}

pub(super) struct Server {
    pub invite: String,
    calls: Receiver<Call>,
    _stop: mpsc::Sender<()>,
}
impl Server {
    pub(super) fn start() -> Result<Self> {
        // Route selection only. UDP connect sends no datagram, and its
        // candidate address is private. Never listen on a wildcard address.
        let route = UdpSocket::bind("0.0.0.0:0")?;
        route.connect("192.168.1.1:9")?;
        Self::bind(route.local_addr()?.ip())
    }
    pub(super) fn bind(ip: IpAddr) -> Result<Self> {
        ensure!(local(ip), "A private IPv4 network is required");
        let session = random_id()?;
        let listener = TcpListener::bind((ip, 0))?;
        listener.set_nonblocking(true)?;
        let invite = format!("{PREFIX}{}/{session}", listener.local_addr()?);
        let (tx, calls) = mpsc::sync_channel(MAX_CLIENTS);
        let (stop, quit) = mpsc::channel();
        std::thread::Builder::new()
            .name("freeshow-audience".into())
            .spawn(move || {
                let mut peers = Vec::<Connection>::new();
                loop {
                    for _ in 0..BATCH {
                        let Ok((socket, addr)) = listener.accept() else {
                            break;
                        };
                        if peers.len() < MAX_CLIENTS
                            && local(addr.ip())
                            && ip.is_loopback() == addr.ip().is_loopback()
                            && let Ok(peer) = Connection::accept(socket)
                        {
                            peers.push(peer);
                        }
                    }
                    peers.retain_mut(|p| p.poll(&session, &tx).unwrap_or(false));
                    let delay = if peers.is_empty() { 30 } else { 8 };
                    if !matches!(
                        quit.recv_timeout(Duration::from_millis(delay)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            invite,
            calls,
            _stop: stop,
        })
    }

    pub(super) fn drain(&self, mut handler: impl FnMut(&str, Request) -> Result<Value>) -> bool {
        let mut changed = false;
        for call in self.calls.try_iter().take(BATCH) {
            if call.cancelled.load(Ordering::Acquire) || Instant::now() >= call.expires {
                continue;
            }
            let update = !matches!(call.request, Request::Poll);
            let response = match handler(&call.participant, call.request) {
                Ok(data) => {
                    changed |= update;
                    Reply::Data(data)
                }
                Err(error) => Reply::Rejected(error.to_string().chars().take(256).collect()),
            };
            let _ = call.reply.try_send(response);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{net::Ipv4Addr, thread};

    fn start() -> Server {
        Server::bind(Ipv4Addr::LOCALHOST.into()).unwrap()
    }

    fn exchange(
        server: &Server,
        peer: &Peer,
        request: Request,
        mut handler: impl FnMut(&str, Request) -> Result<Value>,
    ) -> (bool, Result<Value>) {
        let sender = peer.clone();
        let task = thread::spawn(move || sender.send(request));
        let mut changed = false;
        let limit = Instant::now() + Duration::from_secs(6);
        while !task.is_finished() {
            changed |= server.drain(&mut handler);
            assert!(Instant::now() < limit, "Audience exchange stalled");
            thread::sleep(Duration::from_millis(2));
        }
        (changed, task.join().unwrap())
    }

    #[test]
    fn invitation_requires_a_literal_private_or_loopback_ipv4_address() {
        let token = random_id().unwrap();
        for addr in [
            "0.0.0.0:10000",
            "[::1]:1099",
            "localhost:1060",
            "192.0.2.8:9841",
            "239.2.2.2:1654",
            "169.254.1.1:9854",
            "127.0.0.1:0",
            "192.168.1.1",
            "10.0.0.1:70000",
            "10.0.0.1:8090@localhost:80",
            "10.0.0.1:8090/path",
        ] {
            assert!(
                Peer::parse(&format!("{PREFIX}{addr}/{token}")).is_err(),
                "{addr}"
            );
        }
        for addr in [
            "127.0.0.1:1200",
            "10.0.0.1:50001",
            "172.16.1.1:50002",
            "192.168.0.10:30000",
        ] {
            let peer = Peer::parse(&format!("{PREFIX}{addr}/{token}")).unwrap();
            assert_eq!(peer.destination(), addr);
        }
        for malformed in ["", "abc", "0000000000000000000000000000000x", "0/extra"] {
            assert!(Peer::parse(&format!("{PREFIX}127.0.0.1:1200/{malformed}")).is_err());
        }
        assert!(Server::bind(Ipv4Addr::UNSPECIFIED.into()).is_err());
        assert!(Server::bind(Ipv4Addr::new(192, 0, 2, 5).into()).is_err());
    }

    #[test]
    fn loopback_join_poll_answer_reuse_the_participant_and_preserve_round_identity() {
        let s = start();
        let peer = Peer::parse(&s.invite).unwrap();
        assert!(valid_id(&peer.session) && valid_id(&peer.participant));
        assert_ne!(peer.session, peer.participant);
        let second = Peer::parse(&s.invite).unwrap();
        assert_ne!(peer.participant, second.participant);
        let round = u64::MAX - 5;
        let name = "Chloë 🎤";
        let (changed, result) = exchange(&s, &peer, Request::Join(name.into()), |who, req| {
            assert_eq!(who, peer.participant);
            assert_eq!(req, Request::Join(name.into()));
            Ok(json!({"round":round}))
        });
        assert!(changed);
        assert_eq!(result.unwrap()["round"], round);
        let (changed, result) = exchange(&s, &peer, Request::Poll, |who, req| {
            assert_eq!(who, peer.participant);
            assert_eq!(req, Request::Poll);
            Ok(json!({"question":"Which city?"}))
        });
        assert!(!changed);
        assert_eq!(result.unwrap()["question"], "Which city?");
        let answer = json!({"selected":[0,2],"note":"Lagos"});
        let (changed, result) = exchange(
            &s,
            &peer,
            Request::Answer(round, answer.clone()),
            |who, req| {
                assert_eq!(who, peer.participant);
                assert_eq!(req, Request::Answer(round, answer.clone()));
                Ok(json!(true))
            },
        );
        assert!(changed);
        assert_eq!(result.unwrap(), true);
        let (changed, result) =
            exchange(&s, &second, Request::Answer(round - 1, answer), |who, _| {
                assert_eq!(who, second.participant);
                anyhow::bail!("Round closed")
            });
        assert!(!changed);
        assert_eq!(result.unwrap_err().to_string(), "Round closed");
    }

    #[test]
    fn wrong_token_oversized_and_partial_frames_do_not_block_legitimate_participants() {
        let s = start();
        let good = Peer::parse(&s.invite).unwrap();
        let mut other = Peer::parse(&start().invite).unwrap();
        assert_ne!(good.session, other.session);
        other.address = good.address;
        assert!(other.send(Request::Poll).is_err());
        assert!(good.send(Request::Join("x".repeat(MAX_REQUEST))).is_err());
        assert!(size(&u32::MAX.to_be_bytes(), MAX_REPLY).is_err());
        assert!(size(&[0; 4], MAX_REQUEST).is_err());
        let mut oversized = TcpStream::connect(good.address).unwrap();
        oversized.write_all(&u32::MAX.to_be_bytes()).unwrap();
        let mut slow = TcpStream::connect(good.address).unwrap();
        slow.write_all(&[0, 0, 0]).unwrap();
        let mut count = 0;
        let (_, result) = exchange(&s, &good, Request::Poll, |who, req| {
            count += 1;
            assert_eq!(who, good.participant);
            assert_eq!(req, Request::Poll);
            Ok(json!(42))
        });
        assert_eq!(result.unwrap(), 42);
        assert_eq!(count, 1);
        let (_, result) = exchange(&s, &good, Request::Poll, |_, _| {
            Ok(json!("a".repeat(MAX_REPLY)))
        });
        assert_eq!(
            result.unwrap_err().to_string(),
            "Audience response too large"
        );
    }

    #[test]
    fn timed_out_answer_is_not_applied_when_the_operator_resumes() {
        let server = start();
        let peer = Peer::parse(&server.invite).unwrap();
        // No operator drain while the real socket request is pending.
        assert!(peer.send(Request::Answer(42, json!(3))).is_err());
        assert!(!server.drain(|_, _| panic!("Expired request reached the operator")));
        let (_, reply) = exchange(&server, &peer, Request::Poll, |_, req| {
            assert_eq!(req, Request::Poll);
            Ok(Value::Null)
        });
        assert_eq!(reply.unwrap(), Value::Null);
    }

    #[test]
    fn bounded_drain_discards_cancelled_calls_before_dispatch() {
        let (stop, _) = mpsc::channel();
        let (tx, calls) = mpsc::sync_channel(MAX_CLIENTS);
        let server = Server {
            invite: String::new(),
            calls,
            _stop: stop,
        };
        for n in 0..BATCH + 3 {
            let (reply, _) = mpsc::sync_channel(1);
            assert!(
                tx.try_send(Call {
                    participant: n.to_string(),
                    request: Request::Join(n.to_string()),
                    expires: Instant::now() + Duration::from_secs(10),
                    cancelled: Arc::new(AtomicBool::new(n == 0)),
                    reply
                })
                .is_ok()
            );
        }
        let mut count = 0;
        assert!(server.drain(|id, _| {
            assert_ne!(id, "0");
            count += 1;
            Ok(Value::Null)
        }));
        assert_eq!(count, BATCH - 1);
        assert!(server.drain(|_, _| {
            count += 1;
            Ok(Value::Null)
        }));
        assert_eq!(count, BATCH + 2);
    }
}
