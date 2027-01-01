//! Real TCP loopback only. Never contact an external ingest endpoint.
use super::*;
use std::{
    collections::VecDeque,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, atomic::Ordering},
    thread,
};
const SECRET: &str = "private-key?auth=fixture";
const PRIVATE_APP: &str = "private-ingest";
const STREAM: u32 = 257;

#[test]
fn endpoints_are_private_or_tls_and_never_echo_credentials() {
    for bad in [
        "http://localhost/live",
        "rtmp://example.invalid/app",
        "rtmp://localhost/app",
        "rtmp://8.8.8.8/app",
        "rtmp://100.64.0.1/app",
        "rtmp://[::]/app",
        "rtmp://127.1/app",
        "rtmp://0x7f000001/app",
        "rtmp://[::ffff:127.0.0.1]/app",
        "rtmp://10.1.1.1:0/a",
        "rtmp://10.1.1.1:01/a",
        "rtmps://user:pass@host/app",
        "rtmps://example.invalid:65536/a",
        "rtmps://example.invalid/a?secret",
        "rtmps://example.invalid/a#foo",
        "rtmps://example.invalid/",
        "rtmps://example.invalid/../app",
        "rtmps://example.invalid//app",
        "rtmps://example.invalid/app\r\n",
        "rtmps://example.invalid/a%2fb",
        "rtmps://example.invalid\\app",
        "rtmps://example.invalid/app//",
    ] {
        let error = Target::parse(bad, SECRET).err().expect("unsafe target");
        let text = format!("{error:#}");
        assert!(!text.contains(SECRET) && !text.contains(bad));
    }
    for (valid, display) in [
        ("rtmp://127.0.0.1/live", "rtmp://127.0.0.1:1935"),
        (
            "rtmps://example.invalid:8443/private-ingest/",
            "rtmps://example.invalid:8443",
        ),
        (
            "rtmps://example.invalid/team/private-ingest",
            "rtmps://example.invalid:443",
        ),
        ("rtmp://[::1]/a", "rtmp://[::1]:1935"),
        ("rtmp://192.168.5.2:8000/b", "rtmp://192.168.5.2:8000"),
    ] {
        let t = Target::parse(valid, SECRET).unwrap();
        assert_eq!(t.server(), display);
        for key in ["", "a b", "x\nz", "rtmps://example.invalid/app"] {
            assert!(Target::parse(valid, key).is_err());
        }
    }
}

struct Peer {
    socket: TcpStream,
    parser: Decoder,
    ready: VecDeque<Message>,
}
impl Peer {
    fn next(&mut self) -> Message {
        let mut data = [0; 257];
        loop {
            if let Some(m) = self.ready.pop_front() {
                return m;
            }
            let n = self.socket.read(&mut data).unwrap();
            assert_ne!(n, 0, "publisher hung up");
            self.ready.extend(self.parser.push(&data[..n]).unwrap());
        }
    }
    fn send(&mut self, kind: u8, stream: u32, body: &[u8]) {
        let mut bytes = vec![];
        chunks::encode(
            &mut bytes,
            128,
            if kind <= 6 { 2 } else { 3 },
            kind,
            stream,
            0,
            body,
        )
        .unwrap();
        self.socket.write_all(&bytes).unwrap();
    }
    fn request_publish(&mut self) {
        let mut hello = [0; 1537];
        self.socket.read_exact(&mut hello).unwrap();
        assert_eq!(hello[0], 3);
        assert_eq!(&hello[5..9], &[0; 4]);
        let mut server = [0x33; 1537];
        server[0] = 3;
        server[5..9].fill(0);
        self.socket.write_all(&server).unwrap();
        let mut reply = [0; 1536];
        self.socket.read_exact(&mut reply).unwrap();
        assert_eq!(reply, server[1..]);
        self.socket.write_all(&hello[1..]).unwrap();
        assert_eq!(self.next().kind, 1);
        let connect = self.next();
        assert_eq!(connect.kind, 20);
        assert_eq!(connect.stream, 0);
        assert!(
            connect
                .body
                .windows(PRIVATE_APP.len())
                .any(|v| v == PRIVATE_APP.as_bytes())
        );
        assert!(
            !connect
                .body
                .windows(SECRET.len())
                .any(|v| v == SECRET.as_bytes())
        );
        self.send(5, 0, &(1_000_000u32).to_be_bytes());
        self.send(6, 0, &[0, 15, 66, 64, 2]);
        let mut result = Encoder::command("_result", 1);
        result.0.extend_from_slice(&[5, 3]);
        result.field("code", "NetConnection.Connect.Success");
        result.end();
        self.send(20, 0, &result.0);
        let ack = self.next();
        assert_eq!(ack.kind, 5);
        assert_eq!(ack.body.as_slice(), [0, 15, 66, 64]);
        let create = self.next();
        assert_eq!(create.body.as_slice(), Encoder::create().0.as_slice());
        let mut result = Encoder::command("_result", 2);
        result.0.push(5);
        result.number(STREAM.into());
        self.send(20, 0, &result.0);
        let publish = self.next();
        assert_eq!(publish.stream, STREAM);
        assert!(publish.body.as_slice() == Encoder::publish(SECRET).0.as_slice());
    }
    fn status(&mut self, ok: bool) {
        let mut reply = Encoder::command("onStatus", 0);
        reply.0.extend_from_slice(&[5, 3]);
        reply.field("level", if ok { "status" } else { "error" });
        reply.field(
            "code",
            if ok {
                "NetStream.Publish.Start"
            } else {
                "NetStream.Publish.BadName"
            },
        );
        reply.field("description", SECRET);
        reply.end();
        self.send(20, STREAM, &reply.0);
    }
}
fn server(run: impl FnOnce(Peer) + Send + 'static) -> (Target, thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let target = Target::parse(
        &format!("rtmp://{}/{PRIVATE_APP}", listener.local_addr().unwrap()),
        SECRET,
    )
    .unwrap();
    let task = thread::spawn(move || {
        let socket = listener.accept().unwrap().0;
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket.set_nodelay(true).unwrap();
        run(Peer {
            socket,
            parser: Decoder::new(),
            ready: Default::default(),
        });
    });
    (target, task)
}

#[test]
fn loopback_negotiates_before_media_and_answers_ping() {
    let (target, task) = server(|mut peer| {
        peer.request_publish();
        peer.send(4, 0, &[0, 6, 0x11, 0x22, 0x33, 0x44]);
        peer.status(true);
        let pong = peer.next();
        assert_eq!(pong.kind, 4);
        assert_eq!(pong.body.as_slice(), [0, 7, 0x11, 0x22, 0x33, 0x44]);
        let mut payload = |kind| {
            let m = peer.next();
            assert_eq!(m.kind, kind);
            assert_eq!(m.stream, STREAM);
            m.body
        };
        let meta = payload(18);
        assert!(meta.windows(10).any(|s| s == b"onMetaData"));
        assert!(meta.windows(15).any(|s| s == b"audiosamplerate"));
        let config = payload(9);
        assert_eq!(config[..2], [0x17, 0]);
        let avc = payload(9);
        assert_eq!(avc.len(), 5010);
        assert_eq!(avc[0..5], [0x17, 1, 0, 0, 0]);
        assert_eq!(avc[5..9], 5001u32.to_be_bytes());
        assert_eq!(avc[9], 0x65);
        assert_eq!(payload(8).as_slice(), [0xaf, 0, 0x11, 0x90]);
        assert_eq!(payload(8).as_slice(), [0xaf, 1, 0x21, 0x22]);
        assert_eq!(payload(8).as_slice(), [0xaf, 1, 0x21, 0x23]);
    });
    let mut publisher = target.connect(&AtomicBool::new(false)).unwrap();
    publisher.metadata(1920, 1080, 30, 48000).unwrap();
    let mut unit = vec![
        0, 0, 0, 1, 0x67, 0x64, 0, 0x1f, 0x89, 0, 0, 1, 0x68, 0x83, 0, 0, 0, 1, 0x65,
    ];
    unit.extend_from_slice(&[0x99; 5000]);
    publisher.video(&unit, 0x0100_0000).unwrap();
    assert!(publisher.audio(&[0xff, 0xf1, 0x50], 48000, 0).is_err());
    assert!(publisher.audio(&[0x21], 44100, 0).is_err());
    publisher.audio(&[0x21, 0x22], 48000, 32).unwrap();
    assert!(publisher.audio(&[0x21, 0x22], 48000, 31).is_err());
    publisher.audio(&[0x21, 0x23], 48000, 53).unwrap();
    task.join().unwrap();
}
#[test]
fn rejected_key_or_bad_handshake_never_sends_a_media_packet() {
    for auth in [true, false] {
        let (target, task) = server(move |mut peer| {
            if auth {
                peer.request_publish();
                peer.status(false);
            } else {
                let mut hello = [0; 1537];
                peer.socket.read_exact(&mut hello).unwrap();
                peer.socket.write_all(&[0; 1537]).unwrap();
            }
            let mut b = [0; 16];
            let n = peer.socket.read(&mut b);
            assert!(
                matches!(n, Ok(0))
                    || n.is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
            );
        });
        let err = target.connect(&AtomicBool::new(false)).err().unwrap();
        assert!(!format!("{err:#}").contains(SECRET));
        task.join().unwrap();
    }
}
#[test]
fn stalled_handshake_observes_cancellation_without_waiting_for_the_deadline() {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let (target, task) = server(move |mut peer| {
        let mut buf = [0; 1537];
        peer.socket.read_exact(&mut buf).unwrap();
        signal.store(true, Ordering::Release);
        assert_eq!(peer.socket.read(&mut buf).unwrap(), 0);
    });
    let error = target.connect(&stop).err().unwrap();
    assert!(error.to_string().contains("cancelled"));
    task.join().unwrap();
}
#[test]
fn encrypted_target_never_falls_back_to_plain_rtmp() {
    let (mut target, task) = server(|mut peer| {
        let mut input = [0; 8192];
        let n = peer.socket.read(&mut input).unwrap();
        if n > 0 {
            assert_eq!(input[0], 22); // TLS handshake record.
            assert!(
                !input[..n]
                    .windows(SECRET.len())
                    .any(|s| s == SECRET.as_bytes())
            );
            peer.socket.write_all(b"invalid response").ok();
        }
    });
    target.secure = true;
    assert!(target.connect(&AtomicBool::new(false)).is_err());
    task.join().unwrap();
}
#[test]
fn compressed_and_extended_headers_decode_incrementally_with_interleaving() {
    let mut wire = vec![];
    chunks::encode(&mut wire, 128, 2, 1, 0, 0, &3u32.to_be_bytes()).unwrap();
    let mut a = vec![];
    chunks::encode(&mut a, 3, 4, 20, 257, 0x0102_0304, b"abcdef").unwrap();
    assert_eq!(&a[1..4], &[255; 3]);
    assert_eq!(&a[12..16], &[1, 2, 3, 4]);
    assert_eq!(&a[19..24], &[196, 1, 2, 3, 4]);
    let mut b = vec![];
    chunks::encode(&mut b, 3, 5, 20, 3, 1, b"foo").unwrap();
    wire.extend_from_slice(&a[..19]);
    wire.extend_from_slice(&b);
    wire.extend_from_slice(&a[19..]);
    wire.extend_from_slice(&[0x45, 0, 0, 1, 0, 0, 1, 20, 10, 0x85, 0, 0, 1, 11, 0xc5, 12]);
    let mut decoder = Decoder::new();
    let mut messages = vec![];
    for byte in wire {
        messages.extend(decoder.push(&[byte]).unwrap());
    }
    assert_eq!(messages.len(), 6);
    assert_eq!(messages[1].body.as_slice(), b"foo");
    assert_eq!(messages[2].body.as_slice(), b"abcdef");
    assert_eq!(messages[2].stream, 257);
    for (n, m) in messages[3..].iter().enumerate() {
        assert_eq!(m.body.as_slice(), [10 + n as u8]);
    }
}
#[test]
fn invalid_control_lengths_and_nested_amf_are_bounded() {
    assert!(Decoder::new().push(&[0xc3]).is_err());
    assert!(
        Decoder::new()
            .push(&[3, 0, 0, 0, 1, 0, 1, 20, 0, 0, 0, 0])
            .is_err()
    );
    let mut bad = vec![];
    chunks::encode(&mut bad, 128, 2, 1, 0, 0, &0u32.to_be_bytes()).unwrap();
    assert!(Decoder::new().push(&bad).is_err());
    for bad in [
        vec![10, 255, 255, 255, 255],
        vec![10, 0, 0, 0, 1].repeat(32),
        vec![2, 255, 255, 1],
    ] {
        let mut e = Encoder::command("_result", 1);
        e.0.extend_from_slice(&bad);
        assert!(amf::event(&e.0).is_err());
    }
}

#[test]
fn video_only_emits_no_audio_metadata_and_never_accepts_aac() {
    let (target, task) = server(|mut peer| {
        peer.request_publish();
        peer.status(true);
        let metadata = peer.next();
        assert_eq!(metadata.kind, 18);
        assert!(!metadata.body.windows(5).any(|part| part == b"audio"));
        assert!(
            metadata
                .body
                .windows(12)
                .any(|part| part == b"videocodecid")
        );
        let mut one = [0; 1];
        let result = peer.socket.read(&mut one);
        assert!(
            matches!(result, Ok(0))
                || result.is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
        );
    });
    let mut publisher = target.connect(&AtomicBool::new(false)).unwrap();
    publisher.metadata(1280, 720, 25, 0).unwrap();
    assert!(publisher.audio(&[0x21, 0x22], 48000, 0).is_err());
    drop(publisher);
    task.join().unwrap();
}

#[test]
fn unexpected_redirect_duplicate_status_and_nonintegral_stream_ids_fail_closed() {
    let mut command = Encoder::command("_result", 1);
    command.0.extend_from_slice(&[5, 3]);
    command.field("code", "NetConnection.Connect.Rejected");
    command.field("redirect", "rtmp://127.0.0.1/elsewhere");
    command.end();
    assert!(amf::event(&command.0).is_err());
    let mut command = Encoder::command("onStatus", 0);
    command.0.extend_from_slice(&[5, 3]);
    command.field("code", "NetStream.Publish.Start");
    command.field("code", "NetStream.Publish.BadName");
    command.end();
    assert!(amf::event(&command.0).is_err());
    for id in [f64::NAN, 0., -1., 2.5, u32::MAX as f64 + 1.] {
        let mut command = Encoder::command("_result", 2);
        command.0.push(5);
        command.number(id);
        assert!(amf::event(&command.0).is_err());
    }
}
