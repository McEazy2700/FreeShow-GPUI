//! A single authenticated chat peer, never an application command channel.
//! All socket I/O and Noise handshaking run on a bounded background worker.
//! An invitation is a bearer secret. It has no Debug/serde implementation.
use super::mirror::{Choice, Frame, Mirror, Signal};
use anyhow::{Context, Result, bail, ensure};
use snow::{Builder, TransportState};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const PREFIX: &str = "FS-STAGE1-";
const PROTOCOL: &str = "Noise_NNpsk2_25519_ChaChaPoly_SHA256";
// Snow's 16-bit transport limit includes its 16-byte authentication tag.
const MAX_FRAME: usize = 48 * 1024;
const HANDSHAKE_FRAME: usize = 1024;
const HANDSHAKE: Duration = Duration::from_secs(3);
const IO: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
const INVITATION: Duration = Duration::from_secs(5 * 60);
const SESSION: Duration = Duration::from_secs(12 * 3600);
const HEARTBEAT: Duration = Duration::from_secs(5);

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback()
}

pub(super) fn message(s: &str) -> Result<&str> {
    ensure!(
        s.len() <= 960
            && !s.trim().is_empty()
            && s.chars().count() <= 240
            && !s
                .chars()
                .any(|c| c.is_control()
                    || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Enter 1–240 characters on one line"
    );
    Ok(s.trim())
}

#[derive(Clone)]
pub(in crate::stage) struct Invitation {
    pub address: SocketAddrV4,
    key: Zeroizing<[u8; 32]>,
}
impl Invitation {
    fn generate(address: SocketAddrV4) -> Result<Self> {
        let mut key = Zeroizing::new([0; 32]);
        // Only the OS-backed random source is used from this provider.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        provider
            .secure_random
            .fill(&mut key[..])
            .map_err(|_| anyhow::anyhow!("No secure random source for invitation"))?;
        Ok(Self { address, key })
    }
    pub fn parse(invite: &str) -> Result<Self> {
        ensure!(invite.len() <= 128, "Invalid stage invitation");
        let (location, secret) = invite
            .trim()
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once('/'))
            .context("Paste a stage invitation")?;
        let address = location
            .parse::<SocketAddrV4>()
            .context("Invalid stage address")?;
        ensure!(
            private(*address.ip()) && address.port() >= 1024,
            "Use a private IPv4 stage host"
        );
        let mut key = Zeroizing::new([0; 32]);
        hex::decode_to_slice(secret, &mut key[..]).context("Invalid stage invitation")?;
        ensure!(key.iter().any(|n| *n != 0), "Invalid stage invitation");
        Ok(Self { address, key })
    }

    pub fn copy_text(&self) -> String {
        let secret = Zeroizing::new(hex::encode(&self.key[..]));
        format!("{PREFIX}{}/{}", self.address, secret.as_str())
    }
}

pub(in crate::stage) enum Event {
    Ready(Ipv4Addr),
    Posted(String),
    Incoming(String),
    Stage(Signal),
}

enum Outgoing {
    Chat(String),
    Stage(Vec<u8>),
}

struct Worker {
    stop: Arc<AtomicBool>,
    events: SyncSender<Event>,
    outbound: Receiver<Outgoing>,
}
pub(in crate::stage) struct Link {
    pub mirror: Mirror,
    pub invite: Option<Invitation>,
    pub connected: Option<Ipv4Addr>,
    events: Receiver<Event>,
    outbound: SyncSender<Outgoing>,
    stop: Arc<AtomicBool>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}

impl Link {
    fn spawn(
        invite: Option<Invitation>,
        task: impl FnOnce(Worker) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (send, events) = mpsc::sync_channel(16);
        let (outbound, recv) = mpsc::sync_channel(6);
        let worker = Worker {
            stop: stop.clone(),
            events: send,
            outbound: recv,
        };
        std::thread::Builder::new()
            .name("freeshow-stage-chat".into())
            .spawn(move || {
                // Dropping the channel clears the UI session. Never surface
                // untrusted data or secrets as transport errors or log entries.
                let _ = task(worker);
            })?;
        Ok(Self {
            mirror: Mirror::new(invite.is_some()),
            invite,
            events,
            connected: None,
            outbound,
            stop,
        })
    }
    pub fn host(interface: &str) -> Result<Self> {
        let ip = if interface.trim().is_empty() {
            // Local route selection only, no datagram or DNS lookup. Always
            // bind the TCP listener to one specific private interface.
            let route = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
            route.connect((Ipv4Addr::new(192, 168, 1, 1), 9))?;
            let SocketAddr::V4(addr) = route.local_addr()? else {
                bail!("Private IPv4 required")
            };
            *addr.ip()
        } else {
            interface
                .trim()
                .parse::<Ipv4Addr>()
                .context("Use a local private IPv4 address")?
        };
        ensure!(private(ip), "Use a local private IPv4 address");
        let listener = TcpListener::bind((ip, 0)).context("Cannot listen on this stage address")?;
        listener.set_nonblocking(true)?;
        let SocketAddr::V4(addr) = listener.local_addr()? else {
            bail!("Private IPv4 required")
        };
        let invite = Invitation::generate(addr)?;
        Self::spawn(Some(invite.clone()), move |worker| {
            worker.listen(listener, invite, Instant::now() + INVITATION)
        })
    }
    pub fn join(invite: Invitation) -> Result<Self> {
        Self::spawn(None, move |worker| {
            let socket = TcpStream::connect_timeout(
                &SocketAddr::V4(invite.address),
                Duration::from_millis(1300),
            )?;
            let mut stream = Channel::new(socket, &worker.stop)?;
            let peer = *invite.address.ip();
            let noise = stream.handshake(&invite, true)?;
            drop(invite);
            worker.run(stream, noise, peer)
        })
    }
    pub fn post(&self, s: &str) -> Result<()> {
        ensure!(self.connected.is_some(), "Stage chat is not connected");
        self.outbound
            .try_send(Outgoing::Chat(message(s)?.to_owned()))
            .map_err(|_| anyhow::anyhow!("Stage chat busy or disconnected"))
    }
    fn send_signal(&self, signal: Option<Signal>) -> Result<()> {
        let Some(signal) = signal else { return Ok(()) };
        // A leading NUL is disjoint from the original validated single-line
        // chat protocol. Invalid data is never interpreted as a chat message.
        let mut frame = vec![0];
        serde_json::to_writer(&mut frame, &signal)?;
        ensure!(frame.len() <= MAX_FRAME - 16, "Stage view too large");
        self.outbound
            .try_send(Outgoing::Stage(frame))
            .map_err(|_| anyhow::anyhow!("Stage link busy or disconnected"))
    }
    pub fn choose(&mut self, choice: Choice) -> Result<()> {
        ensure!(self.connected.is_some(), "Stage link is not connected");
        let signal = self.mirror.choose(choice)?;
        self.send_signal(signal)
    }
    pub fn update_stage(&mut self, now: Instant, frame: Frame) -> Result<()> {
        let signal = self.mirror.prepare(now, frame)?;
        self.send_signal(signal)
    }
    pub fn receive(&mut self) -> Result<Option<Event>> {
        match self.events.try_recv() {
            Ok(Event::Ready(ip)) => {
                self.connected = Some(ip);
                self.invite = None;
                Ok(Some(Event::Ready(ip)))
            }
            Ok(e) => Ok(Some(e)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => bail!("Stage link closed"),
        }
    }
}

impl Worker {
    fn listen(self, listener: TcpListener, invite: Invitation, expires: Instant) -> Result<()> {
        while !self.stop.load(Ordering::Acquire) && Instant::now() < expires {
            match listener.accept() {
                Ok((socket, SocketAddr::V4(source)))
                    if private(*source.ip())
                        && source.ip().is_loopback() == invite.address.ip().is_loopback() =>
                {
                    if let Ok(mut stream) = Channel::new(socket, &self.stop)
                        && let Ok(noise) = stream.handshake(&invite, false)
                        && Instant::now() < expires
                    {
                        // A key works for one authenticated connection only.
                        drop(listener);
                        drop(invite);
                        return self.run(stream, noise, *source.ip());
                    }
                }
                Ok(_) => {}
                Err(e) if retry(&e) => {}
                Err(e) => return Err(e.into()),
            }
            std::thread::sleep(POLL)
        }
        Ok(())
    }
    fn dispatch(&self, event: Event) -> Result<()> {
        self.events
            .try_send(event)
            .map_err(|_| anyhow::anyhow!("Stage operator busy or disconnected"))
    }
    fn run(
        &self,
        mut stream: Channel<'_>,
        mut noise: TransportState,
        peer: Ipv4Addr,
    ) -> Result<()> {
        self.dispatch(Event::Ready(peer))?;
        let start = Instant::now();
        let mut sent = start;
        let mut received = start;
        let mut interval = start;
        let mut count = 0;
        let mut output = vec![0u8; MAX_FRAME];
        let mut input = vec![0u8; MAX_FRAME];
        while start.elapsed() < SESSION && received.elapsed() < HEARTBEAT * 3 {
            stream.check(start + SESSION)?;
            match self.outbound.try_recv() {
                Ok(Outgoing::Stage(frame)) => {
                    let n = noise.write_message(&frame, &mut output)?;
                    stream.send(&output[..n], Instant::now() + IO)?;
                    sent = Instant::now();
                }
                Ok(Outgoing::Chat(line)) => {
                    let n = noise.write_message(line.as_bytes(), &mut output)?;
                    stream.send(&output[..n], Instant::now() + IO)?;
                    self.dispatch(Event::Posted(line))?;
                    sent = Instant::now();
                }
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) if sent.elapsed() >= HEARTBEAT => {
                    let n = noise.write_message(&[], &mut output)?;
                    stream.send(&output[..n], Instant::now() + IO)?;
                    sent = Instant::now();
                }
                Err(TryRecvError::Empty) => {}
            }
            // A short timeout on peek keeps both directions responsive. Once
            // a frame begins, all of its bytes share one absolute deadline.
            match stream.socket.peek(&mut [0]) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if retry(&e) => continue,
                Err(e) => return Err(e.into()),
            }
            if interval.elapsed() >= Duration::from_secs(2) {
                interval = Instant::now();
                count = 0;
            }
            count += 1;
            ensure!(count <= 16, "Too many stage frames");
            let n = noise.read_message(stream.read_frame(Instant::now() + IO)?, &mut input)?;
            received = Instant::now();
            if n > 0 && input[0] == 0 {
                let signal = serde_json::from_slice(&input[1..n])?;
                self.dispatch(Event::Stage(signal))?;
            } else if n > 0 {
                let text = message(std::str::from_utf8(&input[..n])?)?;
                self.dispatch(Event::Incoming(text.to_owned()))?;
            }
        }
        Ok(())
    }
}

fn retry(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

struct Channel<'a> {
    socket: TcpStream,
    stop: &'a AtomicBool,
    frame: Vec<u8>,
}
impl<'a> Channel<'a> {
    fn new(socket: TcpStream, stop: &'a AtomicBool) -> Result<Self> {
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(POLL))?;
        socket.set_write_timeout(Some(POLL))?;
        socket.set_nodelay(true)?;
        Ok(Self {
            socket,
            stop,
            frame: vec![0; HANDSHAKE_FRAME],
        })
    }
    fn check(&self, until: Instant) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Acquire) && Instant::now() < until,
            "Stage chat closed"
        );
        Ok(())
    }
    fn read_exact(&mut self, n: usize, until: Instant) -> Result<()> {
        let mut offset = 0;
        while offset < n {
            self.check(until)?;
            match self.socket.read(&mut self.frame[offset..n]) {
                Ok(0) => bail!("Stage disconnected"),
                Ok(got) => offset += got,
                Err(e) if retry(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    fn read_frame(&mut self, until: Instant) -> Result<&[u8]> {
        self.read_exact(2, until)?;
        let n = u16::from_be_bytes([self.frame[0], self.frame[1]]) as usize;
        ensure!((1..=self.frame.len()).contains(&n), "Invalid stage frame");
        self.read_exact(n, until)?;
        Ok(&self.frame[..n])
    }
    fn send(&mut self, data: &[u8], until: Instant) -> Result<()> {
        ensure!((1..=MAX_FRAME).contains(&data.len()), "Invalid stage frame");
        let header = (data.len() as u16).to_be_bytes();
        for mut buf in [&header[..], data] {
            while !buf.is_empty() {
                self.check(until)?;
                match self.socket.write(buf) {
                    Ok(0) => bail!("Stage disconnected"),
                    Ok(n) => buf = &buf[n..],
                    Err(e) if retry(&e) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }

    fn handshake(&mut self, invite: &Invitation, client: bool) -> Result<TransportState> {
        let deadline = Instant::now() + HANDSHAKE;
        let builder = Builder::new(PROTOCOL.parse()?)
            .psk(2, &invite.key)?
            .prologue(PREFIX.as_bytes())?;
        let mut state = if client {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        let mut buf = [0u8; HANDSHAKE_FRAME];
        for writing in [client, !client] {
            if writing {
                let n = state.write_message(&[], &mut buf)?;
                self.send(&buf[..n], deadline)?;
            } else {
                let n = state.read_message(self.read_frame(deadline)?, &mut buf)?;
                ensure!(n == 0, "Unexpected handshake data");
            }
        }
        let mut noise = state.into_transport_mode()?;
        // The responder must confirm that the initiator also holds the PSK
        // before consuming the invitation or allowing any chat messages.
        for writing in [client, !client] {
            if writing {
                let n = noise.write_message(PREFIX.as_bytes(), &mut buf)?;
                self.send(&buf[..n], deadline)?;
            } else {
                let n = noise.read_message(self.read_frame(deadline)?, &mut buf)?;
                ensure!(&buf[..n] == PREFIX.as_bytes(), "Invalid stage confirmation");
            }
        }
        self.frame.resize(MAX_FRAME, 0);
        Ok(noise)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn host() -> Link {
        Link::host("127.0.0.1").unwrap()
    }
    fn invitation(link: &Link) -> Invitation {
        Invitation::parse(&link.invite.as_ref().unwrap().copy_text()).unwrap()
    }
    fn next(link: &mut Link) -> Result<Event> {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if let Some(event) = link.receive()? {
                return Ok(event);
            }
            assert!(
                Instant::now() < deadline,
                "Timed out waiting for stage event"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn ready(link: &mut Link) {
        assert!(matches!(next(link), Ok(Event::Ready(Ipv4Addr::LOCALHOST))));
        assert!(link.invite.is_none());
    }

    #[test]
    fn invitation_only_accepts_literal_private_or_loopback_ipv4() {
        let key = "ab".repeat(32);
        for host in [
            "127.0.0.1:51200",
            "192.168.1.1:55555",
            "172.16.0.1:1024",
            "10.0.0.1:12345",
        ] {
            let text = format!("{PREFIX}{host}/{key}");
            assert_eq!(Invitation::parse(&text).unwrap().copy_text(), text);
        }
        for invalid in [
            "0.0.0.0:5432",
            "example.invalid:1234",
            "127.0.0.1:80",
            "127.0.0.1:0",
            "169.254.1.2:1234",
            "172.15.0.1:1234",
            "172.32.0.1:1234",
            "[::1]:4545",
            "224.0.0.1:4321",
            "255.255.255.255:4321",
            "192.0.2.1:4545",
            "127.0.0.1:1234/path",
        ] {
            assert!(Invitation::parse(&format!("{PREFIX}{invalid}/{key}")).is_err());
        }
        for bad in [
            "00".repeat(32),
            "A".repeat(63),
            "z".repeat(64),
            "AA".repeat(33),
        ] {
            assert!(Invitation::parse(&format!("{PREFIX}127.0.0.1:4444/{bad}")).is_err());
        }
        assert!(Link::host("0.0.0.0").is_err());
    }

    #[test]
    fn authenticated_duplex_chat_disposes_listener_and_disconnects_on_drop() {
        let mut a = host();
        let invite = invitation(&a);
        assert!(a.post("Too early").is_err());
        let mut b = Link::join(invite.clone()).unwrap();
        ready(&mut a);
        ready(&mut b);
        // A consumed invitation has no listener behind it.
        let mut duplicate = Link::join(invite).unwrap();
        assert!(next(&mut duplicate).is_err());
        a.post("  Stand by 🎙  ").unwrap();
        assert!(matches!(next(&mut b),Ok(Event::Incoming(s)) if s=="Stand by 🎙"));
        assert!(matches!(next(&mut a),Ok(Event::Posted(s)) if s=="Stand by 🎙"));
        b.post("準備完了").unwrap();
        assert!(matches!(next(&mut a),Ok(Event::Incoming(s)) if s=="準備完了"));
        assert!(matches!(next(&mut b),Ok(Event::Posted(s)) if s=="準備完了"));
        // The protocol transports text verbatim, never remote commands.
        b.post("{interaction_answer} /clear").unwrap();
        assert!(matches!(next(&mut a),Ok(Event::Incoming(s)) if s=="{interaction_answer} /clear"));
        assert!(matches!(next(&mut b), Ok(Event::Posted(_))));
        drop(a);
        assert!(next(&mut b).is_err());
    }

    #[test]
    fn paired_stage_content_needs_two_consents_and_stops_without_ending_chat() {
        use crate::stage::layout::{Item, Kind, Layout};
        use std::borrow::Cow;
        let mut host = host();
        let mut guest = Link::join(invitation(&host)).unwrap();
        ready(&mut host);
        ready(&mut guest);
        let layout = Layout {
            items: vec![
                Item::new(Kind::Current),
                Item::new(Kind::Notes),
                Item::new(Kind::Chat),
            ],
            ..Default::default()
        };
        let frame = || {
            Frame::capture(&layout, |i, _| {
                if i == 0 {
                    Cow::Owned("A".repeat(2048))
                } else {
                    Cow::Borrowed("Private rehearsal")
                }
            })
        };
        fn transfer(to: &mut Link) {
            let Event::Stage(signal) = next(to).unwrap() else {
                panic!("Expected stage signal")
            };
            to.mirror.receive(signal).unwrap();
        }
        assert!(host.update_stage(Instant::now(), frame()).is_err());
        host.choose(Choice::Review).unwrap();
        host.choose(Choice::Offer).unwrap();
        transfer(&mut guest);
        assert!(guest.mirror.received.is_none());
        assert!(host.update_stage(Instant::now(), frame()).is_err());
        guest.choose(Choice::Follow).unwrap();
        transfer(&mut host);
        host.update_stage(Instant::now(), frame()).unwrap();
        transfer(&mut guest);
        let view = guest.mirror.received.as_ref().unwrap();
        assert_eq!(view.items[0].label.len(), 2048);
        assert_eq!(view.items[1].label, "Private rehearsal");
        assert_eq!(view.items[2].label, "");
        host.choose(Choice::Stop).unwrap();
        transfer(&mut guest);
        assert!(guest.mirror.received.is_none());
        guest.post("Ready").unwrap();
        assert!(matches!(next(&mut host), Ok(Event::Incoming(v)) if v=="Ready"));
    }

    #[test]
    fn wrong_key_and_invalid_frames_cannot_claim_the_invitation() {
        let mut a = host();
        let mut wrong = invitation(&a);
        wrong.key[0] ^= 1;
        let mut bad = Link::join(wrong).unwrap();
        assert!(next(&mut bad).is_err());
        assert!(a.receive().unwrap().is_none());
        let invite = invitation(&a);
        let mut oversized = TcpStream::connect(invite.address).unwrap();
        oversized.write_all(&u16::MAX.to_be_bytes()).unwrap();
        drop(oversized);
        let mut b = Link::join(invite).unwrap();
        ready(&mut a);
        ready(&mut b);
    }

    #[test]
    fn single_line_unicode_and_length_limits() {
        for bad in [
            "",
            " ",
            "Line\nnext",
            "a\tb",
            "a\u{2028}b",
            "x\u{202e}abc",
            "\0",
        ] {
            assert!(message(bad).is_err());
        }
        assert!(message(&"X".repeat(241)).is_err());
        assert!(message(&"🎤".repeat(240)).is_ok());
    }

    #[test]
    fn a_partial_frame_is_cancelled_or_expires_by_absolute_deadline() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (stream, _) = server.accept().unwrap();
        let stop = AtomicBool::new(false);
        let mut channel = Channel::new(stream, &stop).unwrap();
        client.write_all(&[0, 20, 1]).unwrap();
        assert!(
            channel
                .read_frame(Instant::now() + Duration::from_millis(30))
                .is_err()
        );
        stop.store(true, Ordering::Release);
        assert!(channel.send(&[1], Instant::now() + IO).is_err());
    }

    #[test]
    fn expired_invitation_releases_the_listener_without_a_peer() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let SocketAddr::V4(addr) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        let invite = Invitation::generate(addr).unwrap();
        let mut host = Link::spawn(Some(invite.clone()), move |worker| {
            worker.listen(listener, invite, Instant::now())
        })
        .unwrap();
        assert!(next(&mut host).is_err());
        assert!(host.connected.is_none());
        let mut late = Link::join(invitation(&host)).unwrap();
        assert!(next(&mut late).is_err());
    }
}
