use super::*;
use futures::executor::block_on;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

fn plan(object: Object) -> Plan {
    Plan {
        object,
        location: Location::parse("examples.invalid:9443", "auto", "team", "A B/α + %").unwrap(),
        credentials: Credentials {
            access: Zeroizing::new("EXAMPLEID".into()),
            secret: Zeroizing::new("synthetic-secret-never-used".into()),
            token: Zeroizing::new("sample-private-token".into()),
        },
    }
}
#[test]
fn normalize_upstream_aws_and_path_style_targets() {
    assert_eq!(
        Location::parse("", "", "freeshow", "")
            .unwrap()
            .target("current.zip"),
        "https://freeshow.s3.us-east-1.amazonaws.com/current.zip"
    );
    assert_eq!(
        Location::parse("", "us-west-1", "team.backups", "")
            .unwrap()
            .target("current.zip"),
        "https://s3.us-west-1.amazonaws.com/team.backups/current.zip"
    );
    assert_eq!(
        Location::parse("https://r2.example.invalid/", "auto", "team/team a/", "")
            .unwrap()
            .target("previous.zip"),
        "https://r2.example.invalid/team/team%20a/previous.zip"
    );
    assert_eq!(
        plan(Object::Previous).target(),
        "https://examples.invalid:9443/team/A%20B/%CE%B1%20%2B%20%25/previous.zip"
    );
    for endpoint in [
        "//",
        "http://localhost:9000",
        "https://user@host.invalid",
        "host.invalid?query",
        "example.invalid/path",
        "example.invalid:0",
        "example.invalid#part",
        "a\nb",
    ] {
        assert!(
            Location::parse(endpoint, "", "team", "").is_err(),
            "{endpoint}"
        );
    }
    for prefix in ["../shared", "a/./b", "a//b", "a\\b", "a\nb"] {
        assert!(Location::parse("", "", "team", prefix).is_err());
    }
    assert!(Location::parse("", "", "team/a", "b").is_err());
    assert!(Location::parse("", "", "bad.bucket..name", "").is_err());
    assert!(Location::parse("", "bad/region", "team", "").is_err());
}
#[test]
fn signed_uploads_are_unique_create_only_and_never_address_shared_objects() {
    let body = Bytes::from_static(b"PK\x03\x04synthetic");
    for object in [Object::Current, Object::Previous] {
        let p = plan(object);
        assert!(p.request(Some(body.clone())).is_err());
        let get = p.request(None).unwrap();
        assert_eq!(get.method(), Method::GET);
        assert_eq!(get.uri().to_string(), p.target());
        assert_eq!(get.headers()["host"], "examples.invalid:9443");
        assert!(get.headers()["authorization"].is_sensitive());
        assert!(get.headers()["x-amz-security-token"].is_sensitive());
    }
    let p = plan(Object::Archive(Uuid::new_v4()));
    assert_ne!(p.target(), plan(Object::Archive(Uuid::new_v4())).target());
    assert!(p.request(None).is_err());
    let put = p.request(Some(body.clone())).unwrap();
    assert_eq!(put.method(), Method::PUT);
    assert!(put.uri().path().contains("/manual-backups/freeshow-"));
    let h = put.headers();
    assert_eq!(h["if-none-match"], "*");
    assert_eq!(h["content-type"], "application/zip");
    assert_eq!(
        h["x-amz-content-sha256"],
        hex::encode(Sha256::digest(&body))
    );
    assert!(h["authorization"].to_str().unwrap().contains("SignedHeaders=content-type;host;if-none-match;x-amz-content-sha256;x-amz-date;x-amz-security-token"));
    let debug = format!("{h:?}");
    for marker in ["EXAMPLEID", "synthetic-secret", "sample-private-token"] {
        assert!(!debug.contains(marker));
    }
    assert_eq!(
        block_on(put.into_body().collect()).unwrap().to_bytes(),
        body
    );
}
#[test]
fn mock_responses_refuse_redirects_conflicts_truncation_and_untrusted_error_messages() {
    let zip = Bytes::from_static(b"PK\x03\x04synthetic");
    let mock = |status, body| {
        Response::builder()
            .status(status)
            .body(Full::new(body))
            .unwrap()
    };
    assert_eq!(
        block_on(accept(mock(200, zip.clone()), false)).unwrap(),
        zip
    );
    assert!(block_on(accept(mock(200, Bytes::new()), true)).is_ok());
    for status in [206, 301, 302, 307, 308, 401, 403, 404, 409, 412, 429, 500] {
        for upload in [true, false] {
            let e = block_on(accept(
                mock(status, Bytes::from_static(b"private reply")),
                upload,
            ))
            .unwrap_err()
            .to_string();
            assert!(!e.contains("private reply"));
        }
    }
    for (name, v) in [
        ("content-length", (LIMIT + 1).to_string()),
        ("content-length", "12".into()),
        ("content-encoding", "gzip".into()),
        ("content-range", "bytes 0-4/50".into()),
    ] {
        let response = Response::builder()
            .header(name, v)
            .body(Full::new(zip.clone()))
            .unwrap();
        assert!(block_on(accept(response, false)).is_err());
    }
    assert!(block_on(accept(mock(200, Bytes::from_static(b"<Error/>")), true)).is_err());
    assert!(block_on(accept(mock(200, Bytes::from_static(b"not zip")), false)).is_err());
    assert!(
        plan(Object::Current)
            .transfer(None, &AtomicBool::new(true))
            .is_err()
    );
}
#[test]
fn local_plaintext_peer_cannot_receive_a_signed_request() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut p = plan(Object::Current);
    p.location = Location::parse(
        &listener.local_addr().unwrap().to_string(),
        "auto",
        "team",
        "",
    )
    .unwrap();
    listener.set_nonblocking(true).unwrap();
    let peer = thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(8);
        let mut socket = loop {
            if let Ok((s, _)) = listener.accept() {
                break s;
            }
            assert!(Instant::now() < end, "No TLS client handshake");
            thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut bytes = [0u8; 4096];
        let n = socket.read(&mut bytes).unwrap();
        assert!(n > 0 && bytes[0] == 22, "Expected a TLS handshake record");
        let message = String::from_utf8_lossy(&bytes[..n]);
        assert!(
            !message.contains("EXAMPLEID")
                && !message.contains("Authorization")
                && !message.contains("current.zip")
        );
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nPK\x03\x04");
    });
    let error = p
        .transfer(None, &AtomicBool::new(false))
        .unwrap_err()
        .to_string();
    assert!(error.contains("HTTPS connection failed"));
    peer.join().unwrap();
}
