use super::{Grant, Request, Signal, client};
use serde_json::json;
use std::time::{Duration, Instant};
use std::{
    io::{Read, Write},
    net::TcpListener,
};

fn sample() -> Signal {
    Signal::new(
        "light",
        "http://127.0.0.1:4400/scene",
        "POST",
        "application/json",
        r#"{"state":"open"}"#,
    )
    .unwrap()
}
#[test]
fn reject_unauthorized_destinations_and_invalid_payloads() {
    for url in [
        "file:///etc/hosts",
        "http://example.org",
        "http://169.254.169.254",
        "https://user@server",
        "https://host/#x",
        "https://host/?key=secret",
        "https://host/\ntest",
    ] {
        assert!(Signal::new("light", url, "POST", "", "").is_err());
    }
    for (method, mime, body) in [
        ("CONNECT", "", ""),
        ("GET", "", "x"),
        ("POST", "text/plain\n", ""),
        ("PUT", "application/json", "{"),
    ] {
        assert!(Signal::new("test", "https://example.org/", method, mime, body).is_err());
    }
}
#[test]
fn binding_matches_only_the_reviewed_command_and_payload() {
    let at = Instant::now();
    let grant = Grant {
        at,
        signal: sample(),
    };
    let data = json!({"action":"emit_action","emitter":"light","templateValues":[{"name":"state","value":"open"}]});
    let req = Request::parse(&data).unwrap();
    assert!(grant.eligible(&req, at, at));
    assert!(!grant.eligible(&req, at - Duration::from_secs(1), at));
    assert!(!grant.eligible(&req, at, at + Duration::from_secs(30)));
    for field in [json!("close"), json!(""), json!(1)] {
        let mut altered = data.clone();
        altered["templateValues"][0]["value"] = field;
        assert!(!Request::parse(&altered).is_ok_and(|r| grant.eligible(&r, at, at)));
    }
    let mut direct = json!({"action":"send_rest_command","url":grant.signal.url,"method":"POST","contentType":"application/json","payload":grant.signal.body});
    assert!(grant.eligible(&Request::parse(&direct).unwrap(), at, at));
    direct["url"] = json!("http://127.0.0.1:4400/other");
    assert!(!grant.eligible(&Request::parse(&direct).unwrap(), at, at));
}
#[test]
fn local_receiver_gets_exact_body_no_credentials_and_no_redirects() {
    for code in [204, 307] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut signal = sample();
        signal.url = format!("http://{}/test", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut command = Vec::new();
            while !command.ends_with(signal.body.as_bytes()) {
                let mut part = [0; 1024];
                let n = sock.read(&mut part).unwrap();
                assert!(n > 0 && command.len() < 4096);
                command.extend_from_slice(&part[..n]);
            }
            let s = String::from_utf8(command).unwrap().to_lowercase();
            assert!(s.starts_with("post /test http/1.1\r\n"));
            assert!(s.contains("content-type: application/json"));
            assert!(!s.contains("authorization:") && !s.contains("cookie:"));
            write!(sock,"HTTP/1.1 {code} Result\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            listener
        });
        let result = client::send(Signal {
            body: sample().body,
            ..signal
        });
        let listener = thread.join().unwrap();
        assert_eq!(result.ok(), (code == 204).then_some(204));
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());
    }
}
