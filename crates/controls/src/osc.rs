//! FreeShow OSC transport over UDP. Process small immediate bundles in order.
//! Delayed packets are rejected rather than triggering a slide before its cue.
use crate::{Action, Signal, Source};
use anyhow::{Context, Result, ensure};
use rosc::{OscMessage, OscPacket, OscType};
use serde_json::Value;
use std::net::{SocketAddrV4, UdpSocket};

const MAX_BYTES: usize = 4096;
const MAX_SIGNALS: usize = 16;

fn endpoint(s: &str) -> Result<SocketAddrV4> {
    let address = s
        .trim()
        .parse::<SocketAddrV4>()
        .context("Use an IPv4 address and UDP port")?;
    ensure!(
        address.port() != 0 && (address.ip().is_loopback() || address.ip().is_private()),
        "Choose a private network address and port"
    );
    Ok(address)
}

fn valid_path(s: &str) -> bool {
    s.starts_with('/')
        && s.len() > 1
        && s.len() <= 512
        && !s.contains("//")
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "*,?[]{}#".contains(c))
}

/// Text form matches the FreeShow emitter. Integers, floats and booleans use
/// their OSC wire types. JSON objects travel as one string including spaces.
pub fn format_message(spec: &str) -> Result<Vec<u8>> {
    ensure!(
        spec.len() <= MAX_BYTES && !spec.contains('\0'),
        "Invalid OSC message"
    );
    let input = spec.trim();
    let (addr, rest) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    ensure!(valid_path(addr), "Enter an OSC path starting with /");
    let mut args = Vec::new();
    if rest.trim_start().starts_with('{') {
        let json = serde_json::from_str::<Value>(rest)?;
        args.push(OscType::String(json.to_string()));
    } else {
        for arg in rest.split_ascii_whitespace() {
            ensure!(args.len() < 32, "Maximum 32 OSC arguments");
            args.push(match arg {
                "true" => OscType::Bool(true),
                "false" => OscType::Bool(false),
                s if let Ok(n) = s.parse::<i32>() => OscType::Int(n),
                s if let Ok(n) = s.parse::<f32>()
                    && n.is_finite() =>
                {
                    OscType::Float(n)
                }
                s => OscType::String(s.to_owned()),
            });
        }
    }
    let wire = rosc::encoder::encode(&OscPacket::Message(OscMessage {
        addr: addr.into(),
        args,
    }))?;
    ensure!(wire.len() <= MAX_BYTES, "OSC message too large");
    Ok(wire)
}

pub struct Sender {
    socket: UdpSocket,
    pub address: SocketAddrV4,
}
impl Sender {
    pub fn open(target: &str) -> Result<Self> {
        let address = endpoint(target)?;
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_nonblocking(true)?;
        Ok(Self { socket, address })
    }
    pub fn send(&self, spec: &str) -> Result<()> {
        let bytes = format_message(spec)?;
        let n = self.socket.send_to(&bytes, self.address)?;
        ensure!(n == bytes.len(), "Incomplete datagram");
        Ok(())
    }
}

pub struct Listener {
    socket: UdpSocket,
    token: String,
    pub address: SocketAddrV4,
}
impl Listener {
    pub fn open(bind: &str, token: &str) -> Result<Self> {
        let address = endpoint(bind)?;
        let token = token.trim().to_owned();
        ensure!(
            address.ip().is_loopback() || token.len() >= 12,
            "For LAN control use a session key of at least 12 characters"
        );
        let socket = UdpSocket::bind(address)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            token,
            address,
        })
    }
    pub fn poll(&self) -> Vec<Signal> {
        let mut buf = [0; MAX_BYTES + 1];
        let mut signals = Vec::new();
        // Bound per-frame work even with a burst of unrelated datagrams.
        for _ in 0..8 {
            let Ok((n, peer)) = self.socket.recv_from(&mut buf) else {
                break;
            };
            if !matches!(peer.ip(),std::net::IpAddr::V4(v) if v.is_private() || v.is_loopback()) {
                continue;
            }
            if let Some(mut batch) = decode(&buf[..n], &self.token) {
                if signals.len() + batch.len() > MAX_SIGNALS {
                    break;
                }
                signals.append(&mut batch);
            }
        }
        signals
    }
}
fn decode(bytes: &[u8], token: &str) -> Option<Vec<Signal>> {
    if bytes.len() > MAX_BYTES || bytes.len() % 4 != 0 {
        return None;
    }
    let mut result = Vec::new();
    if bytes.starts_with(b"#bundle\0") {
        let (timetag, mut rest) = bytes.get(8..)?.split_at_checked(8)?;
        if timetag != 1u64.to_be_bytes() {
            return None;
        }
        while !rest.is_empty() {
            let (size, data) = rest.split_at_checked(4)?;
            let len = u32::from_be_bytes(size.try_into().ok()?) as usize;
            if result.len() >= MAX_SIGNALS || len % 4 != 0 {
                return None;
            }
            let (packet, tail) = data.split_at_checked(len)?;
            result.push(message(packet, token)?);
            rest = tail;
        }
    } else {
        result.push(message(bytes, token)?);
    }
    Some(result)
}
fn message(data: &[u8], token: &str) -> Option<Signal> {
    if !data.starts_with(b"/") {
        return None;
    }
    let end = data.iter().position(|&v| v == 0)?;
    let tags = data
        .get((end + 1).next_multiple_of(4)..)?
        .strip_prefix(b",")?;
    let n = tags.iter().position(|&v| v == 0)?;
    if n > 32 || tags[..n].iter().any(|&v| !b"ihfdsTF".contains(&v)) {
        return None;
    }
    let (tail, packet) = rosc::decoder::decode_udp(data).ok()?;
    let OscPacket::Message(m) = packet else {
        return None;
    };
    if !tail.is_empty() || !valid_path(&m.addr) {
        return None;
    }
    let first = m.args.first();
    let json = match first {
        Some(OscType::String(v)) if v.trim_start().starts_with('{') => {
            serde_json::from_str::<Value>(v).ok()?
        }
        _ => Value::Null,
    };
    if !token.is_empty() {
        let matches = |s: &str| {
            s == token
                || s.split_once(' ').is_some_and(|(scheme, value)| {
                    scheme.eq_ignore_ascii_case("bearer") && value.trim() == token
                })
        };
        let valid = m
            .args
            .iter()
            .any(|v| matches!(v,OscType::String(s) if matches(s)))
            || [
                "auth",
                "password",
                "token",
                "key",
                "apiKey",
                "authKey",
                "authorization",
                "x-api-key",
            ]
            .iter()
            .any(|k| json[*k].as_str().is_some_and(matches));
        if !valid {
            return None;
        }
    }
    let number = match first {
        Some(OscType::Int(n)) => Some(*n as f64),
        Some(OscType::Long(n)) => Some(*n as f64),
        Some(OscType::Float(n)) => Some(*n as f64),
        Some(OscType::Double(n)) => Some(*n),
        _ => None,
    };
    let action = m
        .addr
        .strip_prefix("/freeshow/")
        .and_then(|p| route(p, &json, number));
    Some(Signal {
        source: Source::Osc(m.addr),
        action,
        midi: None,
    })
}

fn route(path: &str, json: &Value, number: Option<f64>) -> Option<Action> {
    let param = |key: &str| {
        json[key]
            .as_f64()
            .or(number)
            .filter(|n| n.is_finite() && *n >= 0.)
    };
    let index = || {
        param("index")
            .filter(|n| n.fract() == 0. && *n <= u32::MAX as f64)
            .map(|n| n as usize)
    };
    let seek = || {
        param("seconds")
            .filter(|n| *n <= 86400. * 7.)
            .map(|s| (s * 1000.).round() as u64)
    };
    let value = || json["value"].as_str().map(str::to_owned);
    use Action::*;
    Some(match path {
        "slide/next" | "next_slide" => Next,
        "slide/previous" | "previous_slide" => Previous,
        "index_select_slide" => GoTo(index()?),
        "next_project_item" | "next_project_show" => NextShow,
        "previous_project_item" | "previous_project_show" => PreviousShow,
        "index_select_project_item" | "index_select_project_show" => ProjectItem(index()?),
        "name_select_show" => NamedShow(value()?),
        "name_select_slide" => NamedSlide(value()?),
        "id_select_show" | "start_show" => Show {
            key: json["id"].as_str()?.to_owned(),
            start: path == "start_show",
        },
        "id_select_group" => Group(json["id"].as_str()?.to_owned()),
        "index_select_overlay" => Overlay(index()?),
        "clear/all" | "clear_all" => ClearAll,
        "clear/background" | "clear_background" => ClearBackground,
        "clear/slide" | "clear_slide" => ClearSlide,
        "clear/overlays" | "clear_overlays" => ClearOverlays,
        "clear/audio" | "clear_audio" | "stop_audio" => ClearAudio,
        "clear/next_timer" | "clear_next_timer" => ClearNextTimer,
        "clear/drawing" | "clear_drawing" => ClearDrawing,
        "timer/stop" | "stop_timers" => StopTimers,
        "timer/start" | "timer/default/start" => StartTimer,
        "start_timer" | "pause_timers" => Timer {
            action: path.into(),
            key: json["id"].as_str().unwrap_or_default().into(),
        },
        "id_start_timer" | "id_stop_timer" | "id_pause_timer" => Timer {
            action: path.into(),
            key: json["id"].as_str()?.into(),
        },
        "name_start_timer" | "name_pause_timer" => Timer {
            action: path.into(),
            key: value()?,
        },
        "set_next_slide_timer" => {
            Countdown(param("value").filter(|v| *v <= 86400. && v.fract() == 0.)? as u64)
        }
        "toggle_playing_media" => VideoToggle,
        "toggle_media_loop" => VideoLoop,
        "toggle_media_mute" => VideoMute,
        "video_seekto" => VideoSeek(seek()?),
        "audio_seekto" => AudioSeek(seek()?),
        "pause_audio" => AudioPause,
        "mute" => AudioMute,
        "change_volume" if json["useDB"] != true => {
            AudioVolume(param("volume").filter(|v| *v <= 100.)?.round() as u8)
        }
        _ => {
            let parts = path.split('/').collect::<Vec<_>>();
            match parts.as_slice() {
                ["slide", n] => GoTo(n.parse::<u32>().ok()? as usize),
                ["timer", key, op @ ("start" | "stop" | "pause")] => Timer {
                    action: format!("id_{op}_timer"),
                    key: (*key).into(),
                },
                ["show", key, "open" | "start"] => Show {
                    key: (*key).into(),
                    start: parts[2] == "start",
                },
                _ => return None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn action(message: &str) -> Option<Action> {
        decode(&format_message(message).unwrap(), "")?
            .remove(0)
            .action
    }
    #[test]
    fn wire_compatibility_and_json_payloads() {
        assert_eq!(
            format_message("/a 1 true").unwrap(),
            b"/a\0\0,iT\0\0\0\0\x01"
        );
        assert_eq!(action("/freeshow/slide/next"), Some(Action::Next));
        assert_eq!(action("/freeshow/slide/0"), Some(Action::GoTo(0)));
        assert_eq!(action("/freeshow/slide/previous"), Some(Action::Previous));
        assert_eq!(
            action("/freeshow/show/abc/start"),
            Some(Action::Show {
                key: "abc".into(),
                start: true
            })
        );
        assert_eq!(action("/freeshow/clear/audio"), Some(Action::ClearAudio));
        assert_eq!(
            action("/freeshow/timer/clock/start"),
            Some(Action::Timer {
                action: "id_start_timer".into(),
                key: "clock".into()
            })
        );
        assert_eq!(
            action(r#"/freeshow/name_pause_timer {"value":"Tea break"}"#),
            Some(Action::Timer {
                action: "name_pause_timer".into(),
                key: "Tea break".into()
            })
        );
        assert_eq!(action("/freeshow/id_stop_timer"), None);
        assert_eq!(
            action(r#"/freeshow/index_select_slide {"index": 42}"#),
            Some(Action::GoTo(42))
        );
        assert_eq!(
            action("/freeshow/index_select_slide 1"),
            Some(Action::GoTo(1))
        );
        assert_eq!(
            action("/freeshow/video_seekto 1.5"),
            Some(Action::VideoSeek(1500))
        );
        for s in [
            "index_select_slide -1",
            "index_select_slide 1.5",
            "change_volume 101",
            "not_supported",
            "show/abc/stop",
        ] {
            assert_eq!(action(&format!("/freeshow/{s}")), None);
        }
    }
    #[test]
    fn key_is_required_for_lan_and_checked_before_mapping() {
        assert!(Listener::open("192.168.1.123:5505", "").is_err());
        for address in [
            "0.0.0.0:5505",
            "192.0.2.1:5505",
            "127.0.0.1:0",
            "localhost:5505",
        ] {
            assert!(endpoint(address).is_err());
        }
        for spec in [
            r#"/freeshow/index_select_slide {"index": 5, "auth":"example-key"}"#,
            "/freeshow/index_select_slide 5 example-key",
        ] {
            let bytes = format_message(spec).unwrap();
            assert!(decode(&bytes, "wrong-key").is_none());
            assert_eq!(
                decode(&bytes, "example-key").unwrap()[0].action,
                Some(Action::GoTo(5))
            );
        }
        assert!(decode(&format_message("/custom").unwrap(), "example-key").is_none());
    }
    #[test]
    fn immediate_bundle_is_atomic() {
        let one = format_message("/freeshow/slide/next").unwrap();
        let mut bundle = b"#bundle\0".to_vec();
        bundle.extend(1u64.to_be_bytes());
        for _ in 0..2 {
            bundle.extend((one.len() as u32).to_be_bytes());
            bundle.extend(&one);
        }
        assert_eq!(decode(&bundle, "").unwrap().len(), 2);
        for i in 1..one.len() {
            assert!(decode(&one[..i], "").is_none());
        }
        bundle.pop();
        assert!(decode(&bundle, "").is_none());
        assert!(decode(&[0; MAX_BYTES + 4], "").is_none());
    }
    #[test]
    fn udp_round_trip() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap().to_string();
        drop(socket);
        let listener = Listener::open(&address, "").unwrap();
        let sender = Sender::open(&address).unwrap();
        sender.send("/freeshow/next_slide").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if let Some(signal) = listener.poll().first() {
                assert_eq!(signal.action, Some(Action::Next));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("Missing UDP event");
    }
}
