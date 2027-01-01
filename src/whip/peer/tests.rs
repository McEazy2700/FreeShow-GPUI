//! Real str0m offer/answer and encrypted transport. The only "network" here
//! is a FIFO of in-memory datagrams, never a bound socket or remote server.
use super::*;
use std::collections::VecDeque;
use str0m::{change::SdpOffer, media::MediaData, net::Transmit};

fn local(port: u16) -> SocketAddr {
    ([127, 0, 0, 1], port).into()
}

fn answer(offer: &Offer, audio: bool, now: Instant) -> Result<(Rtc, String)> {
    let mut server = configured(local(51002), audio, now)?;
    let input = SdpOffer::from_sdp_string(&offer.sdp)?;
    let answer = server.sdp_api().accept_offer(input)?;
    Ok((server, answer.to_sdp_string()))
}

#[test]
fn private_destinations_cannot_redirect_udp() {
    let endpoint = local(443);
    assert!(permitted(endpoint, local(5000)));
    for a in [
        "127.0.0.2:5000",
        "10.0.0.1:5000",
        "[::1]:5000",
        "127.0.0.1:0",
        "169.254.169.254:80",
        "224.0.0.1:10",
    ] {
        assert!(!permitted(endpoint, a.parse().unwrap()));
    }
    // IP classification only. No DNS, socket or packet.
    let public = "8.8.8.8:443".parse().unwrap();
    assert!(!permitted(public, local(1234)));
    assert!(!permitted(public, "10.20.30.40:4567".parse().unwrap()));
}

#[test]
fn rejects_incomplete_or_unsafe_session_answers() -> Result<()> {
    let now = Instant::now();
    for i in 0..4 {
        let offer = Offer::new(local(51001), false, now)?;
        assert!(!offer.sdp.contains("m=audio"));
        assert!(!offer.sdp.contains("m=application"));
        assert!(offer.sdp.contains("a=sendonly"));
        let (_, text) = answer(&offer, false, now)?;
        let invalid = match i {
            0 => text.replace("127.0.0.1", "127.0.0.2"),
            1 => text.replace("a=recvonly", "a=sendrecv"),
            2 => {
                text.lines()
                    .filter(|l| !l.starts_with("a=candidate:"))
                    .collect::<Vec<_>>()
                    .join("\r\n")
                    + "\r\n"
            }
            _ => "a".repeat(65537),
        };
        assert!(offer.accept(local(443), &invalid).is_err());
    }
    Ok(())
}

struct Pair {
    publisher: Peer,
    remote: Rtc,
    now: Instant,
    received: Vec<MediaData>,
}

impl Pair {
    fn connect(audio: bool) -> Result<Self> {
        let now = Instant::now();
        let offer = Offer::new(local(51001), audio, now)?;
        assert!(offer.sdp.contains("H264/90000"));
        assert!(offer.sdp.contains("packetization-mode=1"));
        assert!(!offer.sdp.contains("VP8"));
        assert_eq!(offer.sdp.contains("m=audio"), audio);
        let (remote, sdp) = answer(&offer, audio, now)?;
        let publisher = offer.accept(local(443), &sdp)?;
        assert_eq!(publisher.allowed, vec![local(51002)]);
        let mut pair = Self {
            publisher,
            remote,
            now,
            received: Vec::new(),
        };
        for _ in 0..500 {
            pair.pump()?;
            if pair.publisher.rtc.is_connected() && pair.remote.is_connected() {
                return Ok(pair);
            }
        }
        bail!("No in-memory ICE/DTLS connection")
    }

    fn drain(
        rtc: &mut Rtc,
        wire: &mut VecDeque<Transmit>,
        received: &mut Vec<MediaData>,
    ) -> Result<()> {
        for _ in 0..4096 {
            match rtc.poll_output()? {
                Output::Timeout(_) => return Ok(()),
                Output::Transmit(packet) => wire.push_back(packet),
                Output::Event(Event::MediaData(data)) => received.push(data),
                Output::Event(_) => {}
            }
        }
        bail!("Unbounded protocol output")
    }
    fn flush(&mut self) -> Result<()> {
        let mut wire = VecDeque::new();
        Self::drain(&mut self.publisher.rtc, &mut wire, &mut self.received)?;
        Self::drain(&mut self.remote, &mut wire, &mut self.received)?;
        for _ in 0..4096 {
            let Some(packet) = wire.pop_front() else {
                break;
            };
            let to_remote = packet.destination == local(51002);
            let target = if to_remote {
                assert!(self.publisher.allowed.contains(&packet.destination));
                &mut self.remote
            } else {
                assert_eq!(packet.destination, local(51001));
                &mut self.publisher.rtc
            };
            assert_eq!(packet.proto, Protocol::Udp);
            receive(
                target,
                packet.destination,
                packet.source,
                &packet.contents,
                self.now,
            )?;
            Self::drain(target, &mut wire, &mut self.received)?;
        }
        assert!(wire.is_empty());
        Ok(())
    }
    fn pump(&mut self) -> Result<()> {
        self.flush()?;
        self.now += Duration::from_millis(10);
        self.publisher.rtc.handle_input(Input::Timeout(self.now))?;
        self.remote.handle_input(Input::Timeout(self.now))?;
        self.flush()
    }
    fn send(&mut self, packet: Packet) -> Result<bool> {
        self.pump()?;
        self.publisher
            .tracks
            .send(&mut self.publisher.rtc, packet, self.now)
    }
}
fn video(index: i64) -> Packet {
    // Deliberately larger than the path MTU to exercise H.264 fragmentation,
    // STAP-A on a keyframe, SRTP delivery and depacketization.
    let mut data = if index == 0 {
        vec![
            0, 0, 0, 1, 0x67, 66, 0xe0, 31, 0x80, 0, 0, 0, 1, 0x68, 0xc0, 0, 0, 0, 1, 0x65, 0xb8,
        ]
    } else {
        vec![0, 0, 0, 1, 0x41, 0xc0]
    };
    data.resize(3500, 0x55);
    Packet::Video {
        width: 320,
        height: 192,
        time: index * 400_000,
        data,
    }
}
fn opus(index: i64) -> Packet {
    Packet::Opus {
        data: vec![0xf8, 0xff, 0xfe],
        time: index * 200_000,
    }
}

#[test]
fn in_memory_webrtc_delivers_fragmented_avc_and_stereo_opus() -> Result<()> {
    let mut pair = Pair::connect(true)?;
    for i in 0..10 {
        assert!(pair.send(video(i))?);
        assert!(!pair.send(opus(2 * i))?);
        assert!(!pair.send(opus(2 * i + 1))?);
        pair.pump()?;
    }
    for _ in 0..40 {
        pair.pump()?
    }
    let mut video = Vec::new();
    let mut audio = Vec::new();
    for frame in &pair.received {
        match frame.params.spec().codec {
            Codec::H264 => {
                assert_eq!(frame.time.frequency(), Frequency::NINETY_KHZ);
                assert!(frame.data.ends_with(&[0x55; 512]));
                assert!(frame.seq_range.start() != frame.seq_range.end());
                video.push(frame.time.numer());
            }
            Codec::Opus => {
                assert_eq!(frame.time.frequency(), Frequency::FORTY_EIGHT_KHZ);
                assert_eq!(frame.params.spec().channels, Some(2));
                assert_eq!(frame.data.as_ref(), &[0xf8, 0xff, 0xfe]);
                audio.push(frame.time.numer());
            }
            _ => bail!("Unrequested codec"),
        }
    }
    assert_eq!(video.len(), 10);
    assert_eq!(audio.len(), 20);
    assert!(video.windows(2).all(|v| v[1] - v[0] == 3600));
    assert!(audio.windows(2).all(|v| v[1] - v[0] == 960));
    Ok(())
}
#[test]
fn video_only_refuses_audio_invalid_order_and_changed_dimensions() -> Result<()> {
    let mut pair = Pair::connect(false)?;
    assert!(pair.send(video(1)).is_err());
    assert!(pair.send(video(0))?);
    assert!(pair.send(opus(0)).is_err());
    assert!(
        pair.send(Packet::Audio {
            time: 0,
            data: vec![1],
            rate: 48000
        })
        .is_err()
    );
    assert!(pair.send(video(0)).is_err());
    let mut changed = video(1);
    if let Packet::Video { width, .. } = &mut changed {
        *width = 640;
    }
    assert!(pair.send(changed).is_err());
    Ok(())
}
