//! Single-session WHIP publisher. The approved HTTP endpoint supplies the
//! complete answer. No public STUN service, TURN, trickle server, data channel
//! or fallback socket. str0m owns ICE, DTLS, SRTP and RTP packetization.
use super::{State, http};
use anyhow::{Context, Result, bail, ensure};
use freeshow_media::broadcast::record::live::Packet;
use std::{
    io::ErrorKind,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::{
        Arc,
        atomic::Ordering::{Acquire, Release},
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use str0m::{
    Candidate, Event, IceConnectionState, Input, Output, Rtc,
    change::{SdpAnswer, SdpPendingOffer},
    format::{Codec, FormatParams},
    media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt},
    net::{Protocol, Receive},
};
use zeroize::Zeroizing;
mod media;
#[cfg(test)]
mod tests;

const NEGOTIATION: Duration = Duration::from_secs(18);
const IDLE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(8);

struct Offer {
    rtc: Rtc,
    video: Mid,
    audio: Option<Mid>,
    pending: SdpPendingOffer,
    sdp: Zeroizing<String>,
}
struct Peer {
    rtc: Rtc,
    allowed: Vec<SocketAddr>,
    tracks: media::Tracks,
}

fn configured(local: SocketAddr, audio: bool, now: Instant) -> Result<Rtc> {
    let mut config = Rtc::builder()
        .set_crypto_provider(Arc::new(str0m::crypto::from_feature_flags()))
        .clear_codecs()
        .set_send_buffer_video(4096);
    let codecs = config.codec_config();
    // Packetization mode 1 enables STAP-A/FU-A. Both offers are Baseline.
    codecs.add_h264(108.into(), Some(109.into()), true, 0x42e01f);
    codecs.add_h264(127.into(), Some(121.into()), true, 0x42001f);
    if audio {
        codecs.add_config(
            111.into(),
            None,
            Codec::Opus,
            Frequency::FORTY_EIGHT_KHZ,
            Some(2),
            FormatParams {
                min_p_time: Some(10),
                sprop_stereo: Some(true),
                ..Default::default()
            },
        );
    }
    let mut rtc = config.build(now);
    let host = Candidate::host(local, Protocol::Udp)
        .map_err(|_| anyhow::anyhow!("Invalid WHIP host candidate"))?;
    rtc.add_local_candidate(host)
        .context("Cannot use this WHIP host address")?;
    Ok(rtc)
}
impl Offer {
    fn new(local: SocketAddr, audio: bool, now: Instant) -> Result<Self> {
        let mut rtc = configured(local, audio, now)?;
        let mut api = rtc.sdp_api();
        // RFC 9725 uses a single stream ID for both send-only tracks.
        let mut add = |kind, label: &str| {
            api.add_media(
                kind,
                Direction::SendOnly,
                Some("audience".into()),
                Some(label.into()),
                None,
            )
        };
        let video = add(MediaKind::Video, "video");
        let audio = audio.then(|| add(MediaKind::Audio, "microphone"));
        let (offer, pending) = api.apply().context("Creating WHIP media offer")?;
        let sdp = Zeroizing::new(offer.to_sdp_string());
        Ok(Self {
            rtc,
            video,
            audio,
            pending,
            sdp,
        })
    }

    fn accept(mut self, endpoint: SocketAddr, text: &str) -> Result<Peer> {
        ensure!(
            text.len() <= 65_536
                && text.lines().count() <= 512
                && text.lines().all(|l| l.len() <= 2048)
                && !text.contains('\0'),
            "Unexpected WHIP response size"
        );
        // Parser errors may contain the SDP and its ICE credentials. Keep them
        // out of operator messages.
        let answer = SdpAnswer::from_sdp_string(text)
            .map_err(|_| anyhow::anyhow!("Invalid WHIP session answer"))?;
        ensure!(
            answer.media_lines.len() == 1 + usize::from(self.audio.is_some())
                && answer
                    .media_lines
                    .iter()
                    .all(|m| !m.disabled && m.direction() == Direction::RecvOnly),
            "WHIP must accept all requested send-only tracks"
        );
        let mut allowed = Vec::new();
        let candidates = answer
            .session
            .ice_candidates()
            .chain(answer.media_lines.iter().flat_map(|m| m.ice_candidates()));
        for (n, candidate) in candidates.enumerate() {
            ensure!(n < 64, "Too many WHIP ICE candidates");
            let addr = candidate.addr();
            if candidate.proto() == Protocol::Udp
                && permitted(endpoint, addr)
                && !allowed.contains(&addr)
            {
                allowed.push(addr);
            }
        }
        ensure!(
            !allowed.is_empty(),
            "No permitted UDP media destination in WHIP answer"
        );
        self.rtc
            .sdp_api()
            .accept_answer(self.pending, answer)
            .map_err(|_| anyhow::anyhow!("WHIP rejected the requested media configuration"))?;
        let tracks = media::Tracks::new(&mut self.rtc, self.video, self.audio)?;
        Ok(Peer {
            rtc: self.rtc,
            allowed,
            tracks,
        })
    }
}

fn permitted(endpoint: SocketAddr, addr: SocketAddr) -> bool {
    addr.is_ipv4() == endpoint.is_ipv4()
        && addr.port() != 0
        && !addr.ip().is_multicast()
        && !addr.ip().is_unspecified()
        && if http::public(endpoint.ip()) {
            http::public(addr.ip())
        } else {
            addr.ip() == endpoint.ip()
        }
}

// UDP connect performs a local route lookup. Re-bind to the selected local IP
// without a peer filter because the WHIP server can advertise a separate port.
fn socket(endpoint: SocketAddr) -> Result<UdpSocket> {
    let any: IpAddr = if endpoint.is_ipv4() {
        std::net::Ipv4Addr::UNSPECIFIED.into()
    } else {
        std::net::Ipv6Addr::UNSPECIFIED.into()
    };
    let local = {
        let route = UdpSocket::bind((any, 0))?;
        route.connect(endpoint)?;
        route.local_addr()?.ip()
    };
    let socket = UdpSocket::bind((local, 0))?;
    socket.set_write_timeout(Some(Duration::from_millis(150)))?;
    Ok(socket)
}

pub(super) fn publish(
    target: http::Target,
    audio: bool,
    state: &State,
    rx: Receiver<Receiver<Packet>>,
) -> Result<()> {
    if state.stop.load(Acquire) {
        return Ok(());
    }
    let endpoint = target.resolve(&state.stop)?;
    if state.stop.load(Acquire) {
        return Ok(());
    }
    let socket = socket(endpoint).context("Selecting a local WHIP network interface")?;
    let local = socket.local_addr()?;
    let offer = Offer::new(local, audio, Instant::now())?;
    if state.stop.load(Acquire) {
        return Ok(());
    }
    let session = target.publish(endpoint, &offer.sdp, &state.stop)?;
    let result = offer
        .accept(endpoint, &session.answer)
        .and_then(|mut peer| peer.run(socket, local, state, rx));
    state.ready.store(false, Release);
    let closed = session.close();
    result.and(closed)
}

fn receive(
    rtc: &mut Rtc,
    local: SocketAddr,
    source: SocketAddr,
    bytes: &[u8],
    now: Instant,
) -> Result<()> {
    let Ok(contents) = bytes.try_into() else {
        return Ok(());
    };
    let input = Input::Receive(
        now,
        Receive {
            proto: Protocol::Udp,
            source,
            destination: local,
            contents,
        },
    );
    if rtc.accepts(&input) {
        rtc.handle_input(input)
            .map_err(|_| anyhow::anyhow!("WHIP rejected a media datagram"))?;
    }
    Ok(())
}

impl Peer {
    fn run(
        &mut self,
        socket: UdpSocket,
        local: SocketAddr,
        state: &State,
        rx: Receiver<Receiver<Packet>>,
    ) -> Result<()> {
        let mut source = None;
        let start = Instant::now();
        let mut last = start;
        let mut ready = false;
        let mut buf = vec![0u8; 65_536];
        let mut consecutive = 0;
        loop {
            // Each mutation of str0m is followed by a full poll to Timeout.
            let deadline = loop {
                if state.stop.load(Acquire) {
                    return Ok(());
                }
                ensure!(self.rtc.is_alive(), "WHIP peer closed");
                match self
                    .rtc
                    .poll_output()
                    .map_err(|_| anyhow::anyhow!("WHIP transport failed"))?
                {
                    Output::Timeout(t) => break t,
                    Output::Transmit(t) => {
                        // Check final destinations at the only socket write.
                        // This also covers peer-reflexive ICE and RTCP traffic.
                        if t.proto != Protocol::Udp
                            || t.source != local
                            || !self.allowed.contains(&t.destination)
                        {
                            continue;
                        }
                        let n = socket
                            .send_to(&t.contents, t.destination)
                            .context("Sending WHIP UDP")?;
                        ensure!(n == t.contents.len(), "Short WHIP datagram");
                    }
                    Output::Event(Event::IceConnectionStateChange(
                        IceConnectionState::Disconnected,
                    )) => bail!("WHIP media connection lost"),
                    Output::Event(Event::MediaData(_) | Event::ChannelOpen(_, _)) => {
                        bail!("Unexpected inbound WHIP media")
                    }
                    Output::Event(_) => {}
                }
            };
            let now = Instant::now();
            if !ready {
                ensure!(
                    now.duration_since(start) < NEGOTIATION,
                    "WHIP handshake timed out"
                );
                // is_connected includes ICE, DTLS and installed SRTP contexts.
                if self.rtc.is_connected() {
                    last = now;
                    ready = true;
                    state.ready.store(true, Release);
                }
            }
            if ready {
                ensure!(self.rtc.is_connected(), "WHIP media connection lost");
                if source.is_none() {
                    match rx.try_recv() {
                        Ok(input) => source = Some(input),
                        Err(TryRecvError::Disconnected) => return Ok(()),
                        Err(TryRecvError::Empty) => {
                            ensure!(now.duration_since(last) < IDLE, "Audience did not start")
                        }
                    }
                }
                if let Some(source) = &source {
                    ensure!(now.duration_since(last) < IDLE, "No video from audience");
                    if consecutive < 4 {
                        match source.try_recv() {
                            Ok(packet) => {
                                if state.stop.load(Acquire) {
                                    return Ok(());
                                }
                                if self.tracks.send(&mut self.rtc, packet, now)? {
                                    last = now;
                                    state.sent.fetch_add(1, Release);
                                }
                                consecutive += 1;
                                continue;
                            }
                            Err(TryRecvError::Disconnected) => {
                                bail!("Audience capture interrupted")
                            }
                            Err(TryRecvError::Empty) => {}
                        }
                    }
                }
            }
            consecutive = 0;
            let wait = deadline.saturating_duration_since(now).min(POLL);
            if !wait.is_zero() {
                socket.set_read_timeout(Some(wait))?;
                match socket.recv_from(&mut buf) {
                    Ok((len, source)) => {
                        if self.allowed.contains(&source) && len > 0 {
                            receive(&mut self.rtc, local, source, &buf[..len], Instant::now())?;
                            continue;
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) => {}
                    Err(e)
                        if !ready
                            && matches!(
                                e.kind(),
                                ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
                            ) => {}
                    Err(_) => bail!("Receiving WHIP UDP failed"),
                }
            }
            self.rtc
                .handle_input(Input::Timeout(Instant::now()))
                .map_err(|_| anyhow::anyhow!("WHIP session timer failed"))?;
        }
    }
}
