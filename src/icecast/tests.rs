use super::{State, Target, stream};
use std::{
    io::{Read, Write},
    net::TcpListener,
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn receiver(status: &'static str) -> (Target, std::thread::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/stream.opus", listener.local_addr().unwrap());
    let target = Target::parse(&url, "fixture").unwrap();
    (
        target,
        std::thread::spawn(move || {
            let (mut io, _) = listener.accept().unwrap();
            io.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut header = vec![];
            while !header.ends_with(b"\r\n\r\n") {
                assert!(header.len() < 4096);
                let mut b = [0];
                io.read_exact(&mut b).unwrap();
                header.push(b[0]);
            }
            let header = String::from_utf8(header).unwrap();
            assert!(header.starts_with("PUT /stream.opus HTTP/1.1\r\n"));
            assert!(header.contains("\r\nAuthorization: Basic c291cmNlOmZpeHR1cmU=\r\n"));
            assert!(header.contains("\r\nIce-Public: 0\r\n"));
            assert!(header.contains("\r\nExpect: 100-continue\r\n"));
            write!(io, "HTTP/1.1 {status}\r\nServer: test\r\n\r\n").unwrap();
            let mut body = vec![];
            io.read_to_end(&mut body).unwrap();
            body
        }),
    )
}
#[test]
fn refusal_and_redirect_send_no_audio_or_sensitive_status() {
    for response in ["401 fixture", "409 Conflict", "302 Found", "1000 Invalid"] {
        let (target, server) = receiver(response);
        let err = target.connect(&AtomicBool::new(false)).err().unwrap();
        assert!(!err.to_string().contains("fixture"));
        assert!(server.join().unwrap().is_empty());
    }
}
#[test]
fn local_put_receives_bounded_audio_and_end_on_disconnect() {
    for rate in [44100, 48000] {
        let (target, server) = receiver("100 Continue");
        let state = State::default();
        let mut io = target.connect(&state.stop).unwrap();
        let (tap, mut audio) = freeshow_media::broadcast::record::audio::channel(rate).unwrap();
        let checks = std::cell::Cell::new(0);
        // Timestamp the synthetic callback relative to the actual stream
        // origin. Slow Opus initialization must not turn it into pre-roll.
        let ready = || {
            let start = Instant::now();
            assert!(tap.feed(start + Duration::from_millis(30), 1, &[9000; 128]));
            start
        };
        let result = stream(&mut io, &mut audio, &state, ready, || {
            checks.set(checks.get() + 1);
            checks.get() <= 15
        });
        assert!(result.is_err());
        drop(io);
        let body = server.join().unwrap();
        let mut data = body.as_slice();
        let mut decoder = opus::Decoder::new(48000, opus::Channels::Stereo).unwrap();
        let mut peak = 0;
        for i in 0..8 {
            assert_eq!(&data[..4], b"OggS");
            assert_eq!(
                data[5],
                if i == 0 {
                    2
                } else if i == 7 {
                    4
                } else {
                    0
                }
            );
            let n = data[26] as usize;
            let len = data[27..27 + n].iter().map(|&v| v as usize).sum::<usize>();
            let (page, rest) = data.split_at(27 + n + len);
            data = rest;
            if i >= 2 {
                let mut block = [0i16; 1920];
                assert_eq!(
                    decoder.decode(&page[27 + n..], &mut block, false).unwrap(),
                    960
                );
                peak = peak.max(block.iter().map(|v| v.unsigned_abs()).max().unwrap());
            }
        }
        assert!(data.is_empty(), "Unexpected trailing data at {rate} Hz");
        assert!(
            peak > 1000,
            "Missing microphone pulse at {rate} Hz (peak {peak})"
        );
    }
}
