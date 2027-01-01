use super::*;
use crate::{
    controller::{TestClient, upstream_test_client},
    remote::Action,
};
use std::net::TcpListener;
use tungstenite::handshake::server::{Request, Response};

const SID: &str = "socket_1-A";
fn lines(s: &str) -> V {
    json!([{"type":"text","lines":[{"text":[{"value":s}]}]}])
}
fn fixture(index: usize) -> V {
    json!({"slide":index,"layout":"live","show":{"id":"S1","name":"Service",
        "settings":{"activeLayout":"live"},
        "layouts":{"live":{"slides":[
          {"id":"A","children":{"c2":{"disabled":true}}},
          {"id":"B","disabled":true},{"id":"C"},{"id":"A"}
        ]}},
        "slides":{
            "A":{"children":["c1","c2"],"group":"Opening","items":[
                {"type":"text","lines":[{"text":[{"value":"Bon"},{"value":"jour"}]}]},
                {"type":"media","src":"file:///PRIVATE","lines":[{"text":[{"value":"PRIVATE"}]}]},
                {"hidden":true,"lines":[{"text":[{"value":"PRIVATE"}]}]},
                {"style":"display: none;","lines":[{"text":[{"value":"PRIVATE"}]}]}
            ],"notes":"PRIVATE"},
            "c1":{"items":lines("Welcome")},
            "c2":{"items":lines("Second")},
            "B":{"group":"Private","items":lines("PRIVATE")},
            "C":{"group":".","globalGroup":"Closing_Prayer","items":lines("Goodbye")}
        },
        "media":{"img":{"path":"https://example.invalid/PRIVATE"}}
    }})
}
#[test]
fn endpoints_do_not_accept_public_destinations_paths_or_credentials() {
    for raw in [
        "https://127.0.0.1:5510",
        "ws://localhost:5510",
        "example.invalid:80",
        "127.0.0.1:0",
        "::1",
        "http://192.168.1.5:5510/private",
        "192.168.1.2:5510?key=hidden",
        "http://operator:password@127.0.0.1:5510",
        "1.1.1.1:5510",
        "169.254.169.254:80",
        "[::ffff:127.0.0.1]:5510",
        "[fe80::1%2]:5510",
        "[2606:4700::1]:5510",
        "0.0.0.0:5510",
    ] {
        assert!(address(raw).is_err(), "{raw}");
    }
    for raw in [
        "127.0.0.1:5510",
        "ws://[::1]:5510/",
        "http://[fd00::1]:5510/",
        "192.168.0.9:5510",
        "172.31.5.1:5510",
        "http://10.0.0.7:5510",
    ] {
        assert_eq!(address(raw).unwrap().port(), 5510);
    }
    assert!(connect("127.0.0.1:1", Zeroizing::new("bad\r\n".into())).is_err());
    assert!(connect("127.0.0.1:1", Zeroizing::new("a".repeat(4097))).is_err());
}
#[test]
fn active_layout_is_text_only_and_navigation_obeys_disabled_children_and_revision() {
    let mut out = Output::default();
    assert!(!out.update("SHOW", &fixture(3)["show"]).unwrap());
    let data = fixture(1);
    out.update("OUT", &data).unwrap();
    let rev = out.state.navigator.unwrap();
    assert_eq!(out.state.current.as_deref(), Some("Welcome"));
    assert_eq!(out.state.next.as_deref(), Some("Goodbye"));
    assert_eq!(out.state.next_group.as_deref(), Some("Closing Prayer"));
    assert_eq!(
        out.state
            .entries
            .iter()
            .map(|e| e.index)
            .collect::<Vec<_>>(),
        [0, 1, 4, 5, 6, 7]
    );
    assert!(!format!("{:?}", out.state).contains("PRIVATE"));
    assert!(out.command(Action::Take(rev, 2), Some(rev)).is_none());
    assert!(out.command(Action::Take(rev, 3), Some(rev)).is_none());
    for (action, index) in [
        (Action::First, 0),
        (Action::Last, 7),
        (Action::NextGroup, 4),
        (Action::Take(rev, 5), 5),
    ] {
        assert_eq!(
            out.command(action, Some(rev)),
            Some(("OUT", json!({"id":"S1","layout":"live","index":index})))
        );
    }
    out.update("OUT", &fixture(6)).unwrap();
    assert_eq!(out.state.navigator, Some(rev));
    assert_eq!(
        out.command(Action::PreviousGroup, Some(rev)).unwrap().1["index"],
        4
    );
    out.update(
        "OUT_DATA",
        &json!({"locked":true,"slide":{"id":"S1","index":0,"layout":"live"}}),
    )
    .unwrap();
    assert_eq!(out.state.current.as_deref(), Some("Bonjour"));
    assert!(out.command(Action::Next, Some(rev)).is_none());
    let mut edit = fixture(0);
    edit["locked"] = json!(false);
    edit["show"]["slides"]["A"]["items"] = lines("Edited");
    out.update("OUT", &edit).unwrap();
    let updated = out.state.navigator;
    assert_ne!(Some(rev), updated);
    assert!(out.command(Action::Take(rev, 1), updated).is_none());
    assert!(out.command(Action::First, Some(rev)).is_none());
    out.update(
        "API:get_output",
        &json!({"slide":{"id":"unknown","index":3}}),
    )
    .unwrap();
    assert!(out.state.entries.is_empty() && out.state.current.is_none());
}
#[test]
fn scripture_clear_unsupported_layouts_and_large_messages_do_not_leave_stale_content() {
    let mut out = Output::default();
    out.update("OUT", &fixture(0)).unwrap();
    out.update(
        "OUT",
        &json!({"id":"temp","tempItems":lines("Verse"),"nextSlides":[lines("Next")]}),
    )
    .unwrap();
    assert_eq!(out.state.current.as_deref(), Some("Verse"));
    assert_eq!(out.state.next.as_deref(), Some("Next"));
    assert!(out.state.entries.is_empty());
    let mut invalid = fixture(0);
    invalid["show"]["id"] = json!("../../tmp/file");
    out.update("OUT", &invalid).unwrap();
    assert!(out.state.current.is_none() && out.state.entries.is_empty());
    out.update("OUT", &fixture(0)).unwrap();
    out.update("OUT", &json!({"slide":null})).unwrap();
    assert_eq!(out.state, super::super::State::default());
    assert!(out.update("OUT", &json!({"slide":-1})).is_err());
    let mut huge = fixture(0);
    huge["show"]["layouts"]["live"]["slides"] = V::Array(vec![json!({"id":"A"}); 5001]);
    out.update("OUT", &huge).unwrap();
    assert!(out.state.entries.is_empty());
    assert!(parse(&"[".repeat(200001)).is_err());
    assert!(parse(&" ".repeat(SIZE + 1)).is_err());
}

fn packet(ws: &mut Socket) -> String {
    ws.read().unwrap().into_text().unwrap().to_string()
}
fn event(ws: &mut Socket, channel: &str) -> V {
    let msg = packet(ws);
    let json = parse(msg.strip_prefix("42").unwrap()).unwrap();
    assert_eq!(json[0], "REMOTE");
    assert_eq!(json[1]["id"], SID);
    assert_eq!(json[1]["channel"], channel);
    json[1]["data"].clone()
}
fn host(run: impl FnOnce(&mut Socket) + Send + 'static) -> (SocketAddr, thread::JoinHandle<()>) {
    let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = l.local_addr().unwrap();
    let worker = thread::spawn(move || {
        l.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let stream = loop {
            if let Ok((stream, _)) = l.accept() {
                break stream;
            }
            assert!(start.elapsed() < Duration::from_secs(6));
            thread::sleep(Duration::from_millis(5));
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut ws = tungstenite::accept_hdr(stream, |req: &Request, res: Response| {
            assert_eq!(
                req.uri().path_and_query().unwrap().as_str(),
                "/socket.io/?EIO=4&transport=websocket"
            );
            assert!(req.headers().get("authorization").is_none());
            Ok(res)
        })
        .unwrap();
        write(
            &mut ws,
            r#"0{"sid":"engine1","pingInterval":25000,"pingTimeout":20000,"upgrades":[]}"#.into(),
        )
        .unwrap();
        assert_eq!(packet(&mut ws), "40");
        write(&mut ws, format!("40{}", json!({"sid":SID}))).unwrap();
        assert_eq!(event(&mut ws, "PASSWORD"), V::Null);
        run(&mut ws);
    });
    (address, worker)
}
fn next(
    client: &mut TestClient,
) -> std::result::Result<(Option<usize>, String, usize, bool), String> {
    let start = Instant::now();
    loop {
        if let Some(result) = client.poll() {
            return result;
        }
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "No remote snapshot"
        );
        thread::sleep(Duration::from_millis(10));
    }
}
fn end(ws: &mut Socket) {
    match ws.read() {
        Ok(Message::Close(_)) | Err(Error::ConnectionClosed) | Err(Error::Io(_)) => {}
        _ => panic!("unexpected extra remote command"),
    }
}
#[test]
fn authenticated_loopback_exchanges_live_output_transport_and_addressed_takes() {
    let secret = "synthetic-🤝-\"".repeat(14);
    let expected = secret.clone();
    let (addr, worker) = host(move |ws| {
        emit(ws, "elsewhere", "PASSWORD", json!({"password":true})).unwrap();
        emit(ws, SID, "OUT", fixture(5)).unwrap();
        emit(ws, SID, "PASSWORD", json!({"password":true})).unwrap();
        assert_eq!(event(ws, "ACCESS"), expected);
        emit(ws, SID, "ACCESS", V::Null).unwrap();
        assert_eq!(event(ws, "API:get_output"), V::Null);
        write(ws, "2".into()).unwrap();
        assert_eq!(packet(ws), "3");
        emit(ws, SID, "SHOW", fixture(0)["show"].clone()).unwrap();
        emit(ws, SID, "OUT", fixture(1)).unwrap();
        assert_eq!(event(ws, "API:next_slide"), V::Null);
        assert_eq!(event(ws, "API:previous_slide"), V::Null);
        assert_eq!(
            event(ws, "OUT"),
            json!({"id":"S1","layout":"live","index":4})
        );
        assert_eq!(event(ws, "API:clear_all"), V::Null);
        emit(ws, SID, "OUT_DATA", json!({"locked":true,"slide":null})).unwrap();
        end(ws);
    });
    let mut client = upstream_test_client(addr, &secret).unwrap();
    assert_eq!(
        next(&mut client).unwrap(),
        (Some(2), "Welcome".into(), 6, false)
    );
    for action in [
        Action::Next,
        Action::Previous,
        Action::NextGroup,
        Action::Clear,
    ] {
        client.send(action).unwrap();
    }
    assert_eq!(next(&mut client).unwrap(), (None, String::new(), 0, true));
    client.send(Action::Clear).unwrap();
    thread::sleep(Duration::from_millis(100));
    drop(client);
    worker.join().unwrap();
}
#[test]
fn open_host_never_receives_an_unrequested_password() {
    let (addr, worker) = host(|ws| {
        emit(ws, SID, "ACCESS", V::Null).unwrap();
        assert_eq!(event(ws, "API:get_output"), V::Null);
        emit(ws, SID, "PASSWORD", json!({"password":true})).unwrap();
        emit(ws, SID, "OUT", fixture(0)).unwrap();
        end(ws);
    });
    let mut client = upstream_test_client(addr, "unused").unwrap();
    assert_eq!(next(&mut client).unwrap().1, "Bonjour");
    drop(client);
    worker.join().unwrap();
}
#[test]
fn rejected_password_does_not_retry_or_echo_untrusted_errors() {
    let (addr, worker) = host(|ws| {
        emit(ws, SID, "PASSWORD", json!({"password":true})).unwrap();
        assert_eq!(event(ws, "ACCESS"), "synthetic");
        emit(
            ws,
            SID,
            "ERROR",
            json!({"key":"wrongPass","message":"synthetic"}),
        )
        .unwrap();
    });
    let mut client = upstream_test_client(addr, "synthetic").unwrap();
    assert_eq!(next(&mut client).unwrap_err(), "Incorrect remote password");
    worker.join().unwrap();
}
