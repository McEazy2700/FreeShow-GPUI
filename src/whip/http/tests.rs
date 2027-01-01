//! Synthetic SDP, loopback endpoints, no external TLS or provider calls.
use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

const TOKEN: &str = "synthetic-bearer";
const PATH: &str = "/whip/private-path?signature=synthetic-query%2Fv1";
const OFFER: &str = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=private-offer\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n";
const ANSWER: &str = "v=0\r\no=- 2 2 IN IP4 127.0.0.1\r\ns=private-answer\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\n";
fn redacted(value: &str) {
    for private in [
        TOKEN,
        "private-path",
        "synthetic-query",
        "private-answer",
        "private-offer",
        "session-secret",
    ] {
        assert!(!value.contains(private), "Sensitive information escaped");
    }
}
#[test]
fn strict_origins_and_separate_secrets() {
    for url in [
        "http://localhost/whip",
        "http://1.1.1.1/whip",
        "http://127.1/whip",
        "http://0x7f000001/whip",
        "http://[::]/whip",
        "https://169.254.169.254/latest",
        "https://a:b@example.invalid/whip",
        "https://example.invalid/%0d%0a",
        "https://example.invalid/app#key",
        "https://example.invalid/../admin",
        "https://example.invalid:0/whip",
        "https://example.invalid/path\r\nhost:bad",
        "https://example.invalid/whip?secret=%XX",
        "https://example.invalid//elsewhere",
        "https://example.invalid/%2e%2e/x",
        "file:///whip",
        "rtmps://example.invalid/whip",
    ] {
        redacted(&format!(
            "{:#}",
            Target::parse(url, TOKEN)
                .err()
                .expect("accepted unsafe address")
        ));
    }
    for (address, server) in [
        (
            "https://example.invalid/private-path?token=synthetic-query",
            "https://example.invalid:443",
        ),
        ("http://[::1]/whip", "http://[::1]:80"),
        ("https://[fd00::1]:444/whip", "https://[fd00::1]:444"),
        ("http://10.0.0.1:8080/live", "http://10.0.0.1:8080"),
    ] {
        let target = Target::parse(address, TOKEN).unwrap();
        assert_eq!(target.server(), server);
        redacted(&target.server());
        assert!(Target::parse(address, "a\r\nBad: 1").is_err());
        assert!(Target::parse(address, &"x".repeat(4097)).is_err());
    }
}

#[test]
fn media_and_dns_targets_exclude_private_and_special_ip_ranges() {
    for ip in [
        "0.0.0.0",
        "10.0.0.1",
        "127.0.0.1",
        "100.64.0.1",
        "169.254.1.2",
        "192.0.2.3",
        "192.168.1.1",
        "198.19.1.1",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "::ffff:192.168.0.2",
        "2001:db8::1",
        "2002:c0a8:1234::1",
        "3fff:1::1",
        "fd00::1",
        "fe80::1",
    ] {
        assert!(!public(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["1.1.1.1", "8.8.8.8", "2606:4700:4700::1111"] {
        assert!(public(ip.parse().unwrap()));
    }
}
#[test]
fn delete_resource_never_changes_origin_or_reuses_post_query() {
    let t = Target::parse(&format!("https://example.invalid{PATH}"), TOKEN).unwrap();
    for loc in [
        "https://example.invalid:444/a",
        "http://example.invalid/a",
        "https://other.invalid/a",
        "//example.invalid/a",
        "https://a@example.invalid/a",
        "javascript:prompt(1)",
        "https://example.invalid/whip#secret",
        "/session\r\nX-Bad: yes",
        "../admin",
        "",
        PATH,
    ] {
        assert!(t.origin.resource(PATH, loc).is_err());
    }
    for (location, want) in [
        ("https://EXAMPLE.invalid:443/whip/42", "/whip/42"),
        ("/sessions/123", "/sessions/123"),
        (
            "session/42?key=session-secret",
            "/whip/session/42?key=session-secret",
        ),
        ("./42", "/whip/42"),
        ("?session=42", "/whip/private-path?session=42"),
    ] {
        assert_eq!(t.origin.resource(PATH, location).unwrap().as_str(), want);
    }
}
fn accept(listener: &TcpListener) -> TcpStream {
    let until = Instant::now() + Duration::from_secs(4);
    listener.set_nonblocking(true).unwrap();
    loop {
        if let Ok((tcp, _)) = listener.accept() {
            tcp.set_nonblocking(false).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            return tcp;
        }
        assert!(Instant::now() < until, "No signaling request received");
        thread::sleep(Duration::from_millis(10));
    }
}
fn request(tcp: &mut TcpStream) -> String {
    let mut bytes = vec![];
    let mut byte = [0; 1];
    while !bytes.ends_with(b"\r\n\r\n") {
        tcp.read_exact(&mut byte).unwrap();
        assert!(bytes.len() < 4096);
        bytes.push(byte[0]);
    }
    let mut text = String::from_utf8(bytes).unwrap();
    let size = text
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert!(size <= OFFER.len());
    let mut body = vec![0; size];
    tcp.read_exact(&mut body).unwrap();
    text.push_str(std::str::from_utf8(&body).unwrap());
    text
}
fn serve(reply: String, delete: bool) -> (Target, SocketAddr, thread::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let t = Target::parse(&format!("http://{addr}{PATH}"), TOKEN).unwrap();
    let task = thread::spawn(move || {
        let mut conn = accept(&listener);
        let post = request(&mut conn);
        assert!(post.starts_with(&format!("POST {PATH} HTTP/1.1\r\nHost: {addr}\r\n")));
        assert!(post.contains(&format!("Authorization: Bearer {TOKEN}\r\n")));
        assert!(post.contains("Content-Type: application/sdp\r\n") && post.ends_with(OFFER));
        for part in reply.as_bytes().chunks(47) {
            conn.write_all(part).unwrap();
        }
        drop(conn);
        if delete {
            let mut resource = accept(&listener);
            let req = request(&mut resource);
            assert!(req.starts_with("DELETE /whip/session-secret?id=7 HTTP/1.1\r\n"));
            assert!(req.contains(&format!("Authorization: Bearer {TOKEN}\r\n")));
            assert!(!req.contains("synthetic-query") && !req.contains("private-offer"));
            resource
                .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
                .unwrap();
        }
    });
    (t, addr, task)
}
fn response(headers: &str, body: &str) -> String {
    format!("HTTP/1.1 201 Created\r\nLocation: session-secret?id=7\r\n{headers}\r\n\r\n{body}")
}

#[test]
fn loopback_posts_sdp_with_exact_target_and_deletes_pinned_resource() {
    for (framing, body) in [
        (
            format!("Content-Length: {}", ANSWER.len()),
            ANSWER.to_owned(),
        ),
        (
            "Transfer-Encoding: chunked".into(),
            format!(
                "5\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                &ANSWER[..5],
                ANSWER.len() - 5,
                &ANSWER[5..]
            ),
        ),
        ("Connection: close".into(), ANSWER.to_owned()),
    ] {
        let (t, addr, task) = serve(
            response(
                &format!("Content-Type: Application/SDP; charset=utf-8\r\n{framing}"),
                &body,
            ),
            true,
        );
        let stop = AtomicBool::new(false);
        assert_eq!(t.resolve(&stop).unwrap(), addr);
        let session = t.publish(addr, OFFER, &stop).unwrap();
        assert_eq!(session.answer.as_str(), ANSWER);
        session.close().unwrap();
        task.join().unwrap();
    }
}
#[test]
fn invalid_answers_trigger_best_effort_cleanup_without_echoing_data() {
    for (header, body) in [
        ("Content-Type: text/html", "private-answer"),
        ("Content-Type: application/sdp\r\nContent-Length: 65537", ""),
        (
            "Content-Type: application/sdp\r\nContent-Length: 20\r\nTransfer-Encoding: chunked",
            "",
        ),
        (
            "Content-Type: application/sdp\r\nTransfer-Encoding: chunked",
            "ffffffff\r\n",
        ),
        (
            "Content-Type: application/sdp\r\nContent-Length: 1234",
            "v=0\r\n",
        ),
        ("Content-Type: application/sdp", "private-answer"),
    ] {
        let (t, addr, task) = serve(response(header, body), true);
        let stop = AtomicBool::new(false);
        t.resolve(&stop).unwrap();
        let error = t.publish(addr, OFFER, &stop).err().unwrap();
        redacted(&format!("{error:#}"));
        task.join().unwrap();
    }
}
#[test]
fn redirects_and_foreign_or_missing_locations_are_rejected() {
    for head in [
        "307 Temporary Redirect\r\nLocation: https://example.invalid/private-path",
        "201 Created\r\nLocation: //example.invalid/session-secret",
        "201 Created\r\nLocation: /session\r\nLocation: /other",
        "201 Created",
    ] {
        let (t, addr, task) = serve(
            format!(
                "HTTP/1.1 {head}\r\nContent-Type: application/sdp\r\nContent-Length: 0\r\n\r\n"
            ),
            false,
        );
        let stop = AtomicBool::new(false);
        t.resolve(&stop).unwrap();
        redacted(&format!(
            "{:#}",
            t.publish(addr, OFFER, &stop).err().unwrap()
        ));
        task.join().unwrap();
    }
}
#[test]
fn changed_endpoints_and_cancelled_requests_make_no_connection() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let target = || Target::parse(&format!("http://{addr}/whip"), "").unwrap();
    let stop = AtomicBool::new(false);
    let t = target();
    t.resolve(&stop).unwrap();
    assert!(
        t.publish(SocketAddr::new(addr.ip(), 0), OFFER, &stop)
            .is_err()
    );
    let t = target();
    t.resolve(&stop).unwrap();
    stop.store(true, std::sync::atomic::Ordering::Release);
    assert!(t.publish(addr, OFFER, &stop).is_err());
    assert!(target().resolve(&stop).is_err());
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err());
}

#[test]
fn invalid_tls_never_sends_bearer_or_offer_in_cleartext() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let target = Target::parse(&format!("https://{addr}{PATH}"), TOKEN).unwrap();
    let server = thread::spawn(move || {
        let mut tcp = accept(&listener);
        let mut hello = [0; 8192];
        let n = tcp.read(&mut hello).unwrap();
        if n != 0 {
            assert_eq!(hello[0], 22, "Expected a TLS handshake");
            redacted(&String::from_utf8_lossy(&hello[..n]));
            let _ = tcp.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        }
        drop(tcp);
        // No fallback connection to a plaintext endpoint.
        listener
    });
    let stop = AtomicBool::new(false);
    target.resolve(&stop).unwrap();
    let err = target.publish(addr, OFFER, &stop).err().unwrap();
    redacted(&format!("{err:#}"));
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err());
}
