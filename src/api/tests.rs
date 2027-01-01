use super::{
    command::{Command, group_target, parse},
    snapshot::library,
    wire::Server,
};
use crate::{Cmd, Desk, Project, Show, V, json};
use freeshow_controls::Action;
use gpui::{Context, Window};
use std::{net::TcpStream, sync::Arc, time::Duration};
use tungstenite::{
    Message, WebSocket,
    client::{IntoClientRequest, client},
};

pub(super) const PASSWORD: &str = "unit-test-only-secret";
pub(super) const WAIT: Duration = Duration::from_secs(3);
pub(super) fn connection(server: &Server) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    stream.set_write_timeout(Some(WAIT)).unwrap();
    stream
}
pub(super) fn read(socket: &mut WebSocket<TcpStream>) -> String {
    socket.read().unwrap().into_text().unwrap().to_string()
}
fn assert_closed(socket: &mut WebSocket<TcpStream>) {
    use std::io::ErrorKind;
    use tungstenite::{Error, error::ProtocolError};
    match socket.read() {
        Ok(Message::Close(_))
        | Err(
            Error::AlreadyClosed
            | Error::ConnectionClosed
            | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
        ) => {}
        Err(Error::Io(e))
            if matches!(
                e.kind(),
                ErrorKind::ConnectionAborted
                    | ErrorKind::ConnectionReset
                    | ErrorKind::UnexpectedEof
                    | ErrorKind::BrokenPipe
                    | ErrorKind::NotConnected
            ) => {}
        other => panic!("Expected socket closure, got {other:?}"),
    }
}
fn sample() -> Project {
    let mut p = Project::empty();
    p.shows = vec![
        Arc::new(Show::new(
            "First",
            &[("Intro", "Welcome"), ("Verse", "One"), ("Verse", "Two")],
        )),
        Arc::new(Show::new("Last", &[("End", "Goodbye")])),
    ];
    p
}
#[test]
fn native_json_bearer_auth_and_request_reply() {
    let server = Server::start(0, PASSWORD).unwrap();
    let mut req = format!("ws://127.0.0.1:{}/", server.port)
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Authorization",
        format!("Bearer {PASSWORD}").parse().unwrap(),
    );
    let (mut socket, _) = client(req, connection(&server)).unwrap();
    socket
        .send(Message::text(
            r#"{"action":"get_state","returnId":"untrusted"}"#,
        ))
        .unwrap();
    let request = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(request.data, json!({"action":"get_state"}));
    let value = json!({"action":"get_state","data":{"locked":true}});
    request.reply.send(Some(value.clone())).unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut socket)).unwrap(),
        value
    );
    drop(server);
    assert_closed(&mut socket);
}
#[test]
fn engine_io_open_connect_data_and_variable_exchange() {
    let server = Server::start(0, PASSWORD).unwrap();
    let url = format!(
        "ws://localhost:{}/socket.io/?EIO=4&transport=websocket",
        server.port
    );
    let (mut socket, _) = client(url.as_str(), connection(&server)).unwrap();
    let hello = read(&mut socket);
    let opening: V = serde_json::from_str(hello.strip_prefix('0').unwrap()).unwrap();
    assert!(opening["sid"].is_string());
    assert_eq!(opening["upgrades"], json!([]));
    socket
        .send(Message::text(format!("40{}", json!({"password":PASSWORD}))))
        .unwrap();
    assert!(read(&mut socket).starts_with("40{"));
    for message in [
        json!({"action":"next_slide"}),
        json!({"isVariable":true,"keys":["show_name"]}),
    ] {
        let data = if message["action"].is_string() {
            V::String(message.to_string())
        } else {
            message.clone()
        };
        socket
            .send(Message::text(format!("42{}", json!(["data", data]))))
            .unwrap();
        let request = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(request.data, message);
        let variable = message["isVariable"] == true;
        let reply = json!({"isVariable":true,"values":{"show_name":"Verse"}});
        request
            .reply
            .send(variable.then_some(reply.clone()))
            .unwrap();
        if variable {
            let answer = read(&mut socket);
            assert_eq!(
                serde_json::from_str::<V>(answer.strip_prefix("42").unwrap()).unwrap(),
                json!(["data", reply])
            );
        }
    }
}
#[test]
fn client_auth_never_reaches_the_desk_and_unauthorized_requests_are_rejected() {
    assert!(Server::start(0, "").is_err());
    let server = Server::start(0, PASSWORD).unwrap();
    let url = format!("ws://127.0.0.1:{}/", server.port);
    let (mut socket, _) = client(url.as_str(), connection(&server)).unwrap();
    socket
        .send(Message::text(r#"{"action":"next_slide","auth":"invalid"}"#))
        .unwrap();
    let answer: V = serde_json::from_str(&read(&mut socket)).unwrap();
    assert_eq!(answer["status"], 401);
    assert!(server.rx.try_recv().is_err());
    let (mut socket, _) = client(url.as_str(), connection(&server)).unwrap();
    socket
        .send(Message::text(
            json!({"action":"get_output","token":PASSWORD,"authorization":"no"}).to_string(),
        ))
        .unwrap();
    let request = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(request.data, json!({"action":"get_output"}));
    request.reply.send(None).unwrap();
}
#[test]
fn web_origins_unrecognized_routes_and_large_frames_are_rejected() {
    let server = Server::start(0, PASSWORD).unwrap();
    let url = format!("ws://127.0.0.1:{}/", server.port);
    let mut req = url.as_str().into_client_request().unwrap();
    req.headers_mut()
        .insert("Origin", "https://example.invalid".parse().unwrap());
    assert!(client(req, connection(&server)).is_err());
    let wrong = format!("{url}socket.io/?EIO=4&transport=polling");
    assert!(client(wrong.as_str(), connection(&server)).is_err());
    let (mut socket, _) = client(url.as_str(), connection(&server)).unwrap();
    let _ = socket.send(Message::text("x".repeat(9 * 1024)));
    assert_closed(&mut socket);
    assert!(server.rx.try_recv().is_err());
}
#[test]
fn one_based_indices_and_targeted_shows_are_resolved_before_dispatch() {
    let p = sample();
    let command = |v: V| parse(&v, &p, 0);
    assert_eq!(
        command(json!({"action":"index_select_project_item","index":2})).unwrap(),
        Command::Control(Action::ProjectItem(1))
    );
    assert_eq!(
        command(json!({"action":"name_select_slide","value":"Verse 2"})).unwrap(),
        Command::Control(Action::GoTo(2))
    );
    let show = &p.shows[1];
    let targeted =
        json!({"action":"index_select_slide","index":1,"showId":show.key,"layoutId":show.layout()});
    assert_eq!(
        command(targeted).unwrap(),
        Command::Control(Action::Cue {
            show: show.key.clone(),
            layout: show.layout().into(),
            slide: show.cues[0].id.clone(),
            index: 0
        })
    );
    for index in [
        json!(-1),
        json!(0),
        json!(1.2),
        json!(4),
        json!("2"),
        V::Null,
    ] {
        assert!(command(json!({"action":"index_select_slide","index":index})).is_err());
    }
    assert!(command(json!({"action":"index_select_slide","index":1,"layoutId":"wrong"})).is_err());
    assert!(command(json!({"action":"index_select_slide","index":1,"showId":"missing"})).is_err());
}
#[test]
fn rejects_file_camera_external_and_destructive_commands() {
    let p = sample();
    for action in [
        "play_media",
        "start_camera",
        "start_screen",
        "play_audio",
        "send_rest_command",
        "start_microphone",
        "delete_project",
        "set_show",
        "delete_show",
    ] {
        assert!(parse(&json!({"action":action}), &p, 0).is_err(), "{action}");
    }
    for v in [
        json!({"action":"lock_output","value":"true"}),
        json!({"action":"clear_slide","callbackUrl":"bogus"}),
        json!({"action":"video_seekto","seconds":-1}),
        json!({"action":"change_volume","volume":101}),
    ] {
        assert!(parse(&v, &p, 0).is_err());
    }
}
#[test]
fn library_feedback_keeps_paths_and_sensitive_document_fields_local() {
    let mut p = sample();
    let show = Arc::make_mut(&mut p.shows[0]);
    show.data["media"] = json!({"a":{"path":"/private/full-path.mp4"}});
    show.data["private"] = json!({"token":"sensitive-token"});
    let data = json!({"id":show.key});
    for action in [
        "get_projects",
        "get_project",
        "get_shows",
        "get_show",
        "get_show_layout",
        "get_groups",
        "get_plain_text",
        "get_slide",
    ] {
        let args = if action == "get_project" || action == "get_projects" {
            json!({})
        } else {
            data.clone()
        };
        let value = library(action, &args, &p, 0).unwrap().to_string();
        assert!(!value.contains("full-path"));
        assert!(!value.contains("sensitive-token"));
    }
    let entries = library("get_show_layout", &data, &p, 0).unwrap();
    assert_eq!(entries[0]["index"], 0);
    assert_eq!(entries[1]["id"], p.shows[0].cues[1].id);
}
impl Desk {
    pub(crate) fn api_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        assert!(self.api.server.is_none());
        let original = self.screen.clone();
        let old = self.selection.cue;
        let edit =
            |value: i64| json!({"action":"edit_timer","id":"default","key":"start","value":value});
        let lock = |value: bool| json!({"action":"lock_output","value":value});
        self.handle(Cmd::Page("API"), w, cx);
        self.api_request(&lock(true), w, cx).unwrap();
        assert!(self.locked);
        for cmd in [
            edit(120),
            json!({"action":"timer_seek_add","seconds":5}),
            json!({"action":"random_slide"}),
            json!({"action":"start_timeline"}),
            json!({"action":"mark_active_as_played"}),
            json!({"action":"unmark_all_as_played"}),
            json!({"action":"change_draw_zoom","size":250}),
            json!({"action":"playlist_next"}),
            json!({"action":"mute","value":true}),
        ] {
            assert!(self.api_request(&cmd, w, cx).is_err());
        }
        assert!(
            self.api_request(&json!({"action":"next_slide"}), w, cx)
                .is_err()
        );
        self.api_request(&lock(false), w, cx).unwrap();
        let timer = |desk: &Desk| {
            desk.planner
                .api_timers()
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == "default")
                .unwrap()
                .clone()
        };
        assert_eq!(timer(self)["start"], 300);
        assert!(self.api_request(&edit(0), w, cx).is_err());
        self.api_request(&edit(120), w, cx).unwrap();
        assert_eq!(timer(self)["canEdit"], true);
        assert_eq!(timer(self)["start"], 120);
        self.handle(Cmd::Page("Timers"), w, cx);
        for (redo, value) in [(false, 300), (true, 120), (false, 300)] {
            self.handle(Cmd::Undo(redo), w, cx);
            assert_eq!(timer(self)["start"], value);
        }
        self.handle(Cmd::Page("API"), w, cx);
        self.handle(Cmd::Lock, w, cx);
        assert!(self.api_request(&lock(false), w, cx).is_err());
        self.handle(Cmd::Lock, w, cx);
        self.handle(Cmd::Page("Edit"), w, cx);
        assert!(
            self.api_request(&json!({"action":"clear_all"}), w, cx)
                .is_err()
        );
        let zoom = json!({"action":"change_draw_zoom","size":200,"x":25,"y":80});
        assert!(self.api_request(&zoom, w, cx).is_err());
        assert!(
            self.api_request(&json!({"action":"mark_active_as_played"}), w, cx)
                .is_err()
        );
        self.handle(Cmd::Page("Show"), w, cx);
        self.api_request(&zoom, w, cx).unwrap();
        assert_eq!(self.page, "Draw");
        assert_eq!(
            self.screen.spot.as_ref().and_then(|s| s.zoom(1920.)),
            Some((3840., -480., -864.))
        );
        self.api_request(&json!({"action":"change_draw_zoom","size":100}), w, cx)
            .unwrap();
        assert!(self.screen.spot.is_none());
        self.drawing_action(
            crate::drawing::Action::Select(crate::drawing::Tool::Pen),
            w,
            cx,
        )
        .unwrap();
        self.handle(Cmd::Page("Show"), w, cx);
        self.api_request(&json!({"action":"index_select_slide","index":2}), w, cx)
            .unwrap();
        let state = self
            .api_request(&json!({"action":"get_state","auth":"not echoed"}), w, cx)
            .unwrap()
            .unwrap();
        assert_eq!(state["data"]["index"], 1);
        assert_eq!(state["data"]["live"]["number"], 2);
        assert_eq!(state["data"]["live"]["slideId"], self.cue().id);
        for query in [
            "get_live_cue",
            "get_next_cue",
            "get_timers",
            "get_overlays",
            "get_playlists",
            "get_playing_audio_state",
        ] {
            let reply = self
                .api_request(&json!({"action":query}), w, cx)
                .unwrap()
                .unwrap();
            assert_eq!(reply["action"], query);
        }
        assert!(state.get("auth").is_none());
        self.api_request(&json!({"action":"clear_slide"}), w, cx)
            .unwrap();
        self.api_request(&json!({"action":"clear_slide"}), w, cx)
            .unwrap();
        assert!(self.screen.hide_text);
        self.api_request(&json!({"action":"restore_output"}), w, cx)
            .unwrap();
        assert!(!self.screen.hide_text);
        self.screen = original;
        self.selection.cue = old;
        self.sync(cx);
        assert!(self.api.server.is_none());
    }
}

#[test]
fn global_groups_wrap_and_skip_disabled_occurrences() {
    let mut p = sample();
    let s = Arc::make_mut(&mut p.shows[0]);
    for c in s.cues.iter().skip(1) {
        s.data["slides"][&c.id]["globalGroup"] = json!("verse");
    }
    assert!(matches!(
        group_target(s, Some(1), "verse").unwrap(),
        Action::Cue { index: 2, .. }
    ));
    assert!(matches!(
        group_target(s, Some(2), "verse").unwrap(),
        Action::Cue { index: 1, .. }
    ));
    s.order()[2]["disabled"] = json!(true);
    s.compile().unwrap();
    assert!(matches!(
        group_target(s, Some(1), "verse").unwrap(),
        Action::Cue { index: 1, .. }
    ));
    assert!(group_target(s, None, "missing").is_err());
}

pub(super) fn http(port: u16, method: &str, target: &str, headers: &str, body: &str) -> TcpStream {
    use std::io::Write;
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket.set_write_timeout(Some(WAIT)).unwrap();
    write!(
        socket,
        "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}\r\n{body}"
    )
    .unwrap();
    socket
}
pub(super) fn response(mut socket: TcpStream, status: u16) -> V {
    use std::io::Read;
    let mut raw = String::new();
    socket.read_to_string(&mut raw).unwrap();
    let (headers, body) = raw.split_once("\r\n\r\n").expect("complete HTTP message");
    assert!(
        headers.starts_with(&format!("HTTP/1.1 {status} ")),
        "{headers}"
    );
    assert!(headers.contains("Cache-Control: no-store"));
    assert!(!headers.contains("text/html"));
    assert!(!headers.contains("Access-Control-Allow-Origin"));
    if status == 204 {
        assert!(body.is_empty());
        return V::Null;
    }
    assert!(headers.contains("Content-Type: application/json"));
    assert!(headers.contains(&format!("Content-Length: {}", body.len())));
    serde_json::from_str(body).unwrap()
}
#[test]
fn optional_rest_get_uses_the_same_queue_and_preserves_query_parameters() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let alternate = server.rest_port.unwrap();
    assert_ne!(server.port, alternate);
    for port in [alternate, server.port] {
        let socket = http(
            port,
            "GET",
            "/?action=get_show&data=%7B%22id%22%3A%22A%2BB+C%22%7D",
            &format!("Authorization: Bearer {PASSWORD}\r\n"),
            "",
        );
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, json!({"action":"get_show","id":"A+B C"}));
        let answer = json!({"action":"get_show","data":{"name":"Été"}});
        call.reply.send(Some(answer.clone())).unwrap();
        assert_eq!(response(socket, 200), answer);
    }
}
#[test]
fn rest_post_handles_fragmented_json_and_returns_no_content_for_commands() {
    use std::io::Write;
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let json = json!({"action":"index_select_slide","index":2,"password":PASSWORD}).to_string();
    let headers = format!(
        "Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n",
        json.len()
    );
    let mut socket = http(port, "POST", "/", &headers, &json[..10]);
    std::thread::sleep(Duration::from_millis(40));
    socket.write_all(&json.as_bytes()[10..]).unwrap();
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(call.data, json!({"action":"index_select_slide","index":2}));
    call.reply.send(None).unwrap();
    response(socket, 204);
    let socket = http(
        port,
        "GET",
        "/?action=next_slide",
        &format!("X-API-Key: {PASSWORD}\r\n"),
        "",
    );
    let call = server.rx.recv_timeout(WAIT).unwrap();
    call.reply
        .send(Some(json!({"status":423,"error":"Output locked"})))
        .unwrap();
    assert_eq!(response(socket, 423)["status"], 423);
}
#[test]
fn rest_refuses_ambiguous_framing_untrusted_origins_and_credentials_in_urls() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    for (status, method, target, extra) in [
        (400, "POST", "/", "Transfer-Encoding: chunked\r\n"),
        (
            400,
            "POST",
            "/",
            "Content-Length: 12\r\nContent-Length: 0\r\n",
        ),
        (400, "GET", "/?action=clear_all&action=get_shows", ""),
        (
            400,
            "GET",
            "/?action=get_shows&data=%7B%22action%22%3A%22clear_all%22%7D",
            "",
        ),
        (403, "GET", "/?action=get_show", "Origin: null\r\n"),
        (
            403,
            "GET",
            "/?action=get_show",
            "Sec-Fetch-Mode: same-origin\r\n",
        ),
        (404, "GET", "/index.html", ""),
        (405, "OPTIONS", "/", ""),
        (413, "POST", "/", "Content-Length: 9000\r\n"),
        (415, "POST", "/", "Content-Type: text/plain\r\n"),
    ] {
        let socket = http(port, method, target, &format!("{auth}{extra}"), "");
        assert_eq!(response(socket, status)["status"], status);
    }
    for key in ["", "X-API-Key: incorrect\r\n"] {
        let socket = http(
            port,
            "GET",
            &format!("/?action=clear_all&token={PASSWORD}"),
            key,
            "",
        );
        response(socket, 401);
    }
    assert!(server.rx.try_recv().is_err());
}
#[test]
fn shared_rest_port_keeps_an_idle_websocket_connected() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let mut req = format!("ws://127.0.0.1:{}/", server.port)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("X-API-Key", PASSWORD.parse().unwrap());
    let (mut socket, _) = client(req, connection(&server)).unwrap();
    std::thread::sleep(Duration::from_millis(250));
    socket
        .send(Message::text(r#"{"action":"get_state"}"#))
        .unwrap();
    let call = server.rx.recv_timeout(WAIT).unwrap();
    call.reply
        .send(Some(json!({"action":"get_state","data":true})))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut socket)).unwrap()["data"],
        true
    );
}

#[test]
fn websocket_subscriptions_are_authenticated_read_only_and_stop_immediately() {
    let server = Server::start(0, PASSWORD).unwrap();
    let address = format!("ws://127.0.0.1:{}/", server.port);
    let (mut denied, _) = client(address.as_str(), connection(&server)).unwrap();
    denied
        .send(Message::text(
            json!({"action":"subscribe","events":["state"]}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut denied)).unwrap()["status"],
        401
    );
    assert!(server.rx.try_recv().is_err());
    let (mut socket, _) = client(address.as_str(), connection(&server)).unwrap();
    socket
        .send(Message::text(
            json!({"password":PASSWORD,"action":"subscribe","events":["clear_all"]}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut socket)).unwrap()["status"],
        400
    );
    assert!(server.rx.try_recv().is_err());
    socket
        .send(Message::text(
            json!({"action":"subscribe","events":["slide"],"intervalMs":10000}).to_string(),
        ))
        .unwrap();
    let ack: V = serde_json::from_str(&read(&mut socket)).unwrap();
    assert_eq!(ack["data"]["events"], json!(["slide"]));
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(call.data, json!({"action":"get_live_cue"}));
    call.reply
        .send(Some(json!({"action":"get_live_cue","data":{"index":6}})))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut socket)).unwrap(),
        json!({"action":"get_live_cue","data":{"index":6},"event":"slide"})
    );
    socket
        .send(Message::text(json!({"action":"unsubscribe"}).to_string()))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<V>(&read(&mut socket)).unwrap()["data"]["events"],
        json!([])
    );
    drop(server);
    assert_closed(&mut socket);
}

#[test]
fn media_channels_gain_and_timer_values_are_typed_and_bounded() {
    use super::Track;
    use freeshow_media::Control;
    let p = sample();
    let cmd = |input| parse(&input, &p, 0);
    for (v, db, n) in [
        (0.35, false, 35),
        (1., false, 100),
        (90., false, 90),
        (-6., true, 50),
    ] {
        assert_eq!(
            cmd(json!({"action":"change_volume","volume":v,"useDB":db,"channelId":"deck_b"}))
                .unwrap(),
            Command::Audio(Some("deck_b".into()), Track::Set(Control::Volume(n)))
        );
    }
    assert_eq!(
        cmd(json!({"action":"mute","id":"main","value":false})).unwrap(),
        Command::Audio(Some("main".into()), Track::Mute(Some(false)))
    );
    assert_eq!(
        cmd(json!({"action":"timer_seek_add","seconds":-5,"id":"speaker"})).unwrap(),
        Command::TimerSeek(Some("speaker".into()), -5, true)
    );
    assert_eq!(
        cmd(json!({"action":"toggle_media_mute","value":true})).unwrap(),
        Command::Video(Control::Mute(true))
    );
    for invalid in [
        json!({"action":"change_volume","volume":1,"useDB":true}),
        json!({"action":"mute","value":"true"}),
        json!({"action":"playlist_next","channelId":"not-a-deck"}),
        json!({"action":"playlist_next","path":"local.mp3"}),
        json!({"action":"timer_seek_add","seconds":999999}),
        json!({"action":"timer_seekto","seconds":1.1}),
        json!({"action":"start_playlist","id":"../show"}),
        json!({"action":"name_run_action","value":"Send"}),
    ] {
        assert!(cmd(invalid.clone()).is_err(), "{invalid}");
    }
}

#[test]
fn cue_jumps_skip_disabled_slides_and_resolve_specific_targets() {
    use super::command::jump;
    let mut p = sample();
    let show = Arc::make_mut(&mut p.shows[0]);
    show.order()[1]["disabled"] = json!(true);
    show.compile().unwrap();
    assert_eq!(jump(show, 0, "next_group"), Some(2));
    assert_eq!(jump(show, 2, "previous_group"), Some(0));
    assert_eq!(jump(show, 0, "last_slide"), Some(2));
    assert_eq!(jump(show, 0, "random_slide"), Some(2));
    let disabled = show.cues[1].id.clone();
    let sid = show.cues[2].id.clone();
    assert!(parse(&json!({"action":"id_select_slide","id":disabled}), &p, 0).is_err());
    assert!(matches!(
        parse(&json!({"action":"id_select_slide","slideId":sid}), &p, 0).unwrap(),
        Command::Control(Action::Cue { index: 2, .. })
    ));
}

#[test]
fn metadata_projections_exclude_private_action_configuration_and_sources() {
    let mut p = sample();
    p.interchange_data = Some(Arc::new(json!({"manifest":{
        "actions":{"a":{"name":"Second","triggers":["send_rest_command"],"password":"private"},"b":{"name":"First"}},
        "categories":{"c":{"name":"Songs","file":"private"}},
        "variables":{"v":{"name":"Number","number":0,"token":"private","history":["private"]}}
    }})));
    let data = json!({"id":"v"});
    for key in [
        "get_variables",
        "get_variable",
        "get_actions",
        "get_categories",
    ] {
        let reply = library(key, &data, &p, 0).unwrap().to_string();
        assert!(!reply.contains("private"));
        assert!(!reply.contains("send_rest_command"));
    }
    assert_eq!(library("get_variable", &data, &p, 0).unwrap()["value"], 0);
    assert_eq!(
        library("get_actions", &data, &p, 0).unwrap()[0]["name"],
        "First"
    );
    let card = crate::overlays::Card::message("Hello").unwrap();
    let id = card.api_id().to_owned();
    p.overlays.push(card);
    assert_eq!(
        parse(
            &json!({"action":"id_select_overlay","id":id,"value":true}),
            &p,
            0
        )
        .unwrap(),
        Command::Overlay(0, Some(true))
    );
    assert_eq!(
        parse(&json!({"action":"clear_overlay","id":id}), &p, 0).unwrap(),
        Command::Overlay(0, Some(false))
    );
}
#[test]
fn dynamic_feedback_is_bounded_and_never_reinterprets_inserted_text() {
    use super::snapshot::dynamic;
    let lookup = |key: &str| match key {
        "title" => json!("Welcome {private}"),
        "index" => json!("7"),
        _ => V::Null,
    };
    assert_eq!(
        dynamic("{index} • {title} | {unknown}", lookup).unwrap(),
        "7 • Welcome {private} | {unknown}"
    );
    assert_eq!(dynamic("index", lookup).unwrap(), "7");
    assert_eq!(dynamic("plain", lookup).unwrap(), "plain");
    assert!(dynamic(&"{index}".repeat(17), lookup).is_err());
    assert!(dynamic("{big}", |_| json!("x".repeat(8193))).is_err());
}

#[test]
fn editing_fields_are_never_credentials_and_saved_changes_need_post() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let credentials = format!("Authorization: Bearer {PASSWORD}\r\n");
    for action in [
        "start_scripture",
        "scripture_next",
        "scripture_previous",
        "change_transition",
        "change_slide_timeline_speed",
        "start_slide_timers",
        "start_metronome",
        "id_start_effect",
        "interaction_start",
        "interaction_stop",
        "interaction_next",
        "interaction_previous",
        "change_layout",
        "disable_slide",
        "add_group",
        "rearrange_groups",
        "transpose_show_up",
        "transpose_show_down",
        "set_plain_text",
        "set_show",
        "create_show",
        "set_template",
        "change_output_style",
        "id_select_output_style",
        "name_run_action",
        "run_action",
        "toggle_action",
        "sync_content_provider",
        "id_select_stage_layout",
        "change_stage_output_layout",
        "change_variable",
        "edit_timer",
        "mark_active_as_played",
        "unmark_all_as_played",
    ] {
        response(
            http(port, "GET", &format!("/?action={action}"), &credentials, ""),
            405,
        );
    }
    let post = |key: &str, auth: &str| {
        let body = json!({"action":"edit_timer","key":key,"value":120,"id":"intro"}).to_string();
        http(
            port,
            "POST",
            "/",
            &format!(
                "{auth}Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            ),
            &body,
        )
    };
    response(post(PASSWORD, ""), 401);
    response(post(PASSWORD, &credentials), 400);
    assert!(server.rx.try_recv().is_err());
    let socket = post("start", &credentials);
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(
        call.data,
        json!({"action":"edit_timer","key":"start","value":120,"id":"intro"})
    );
    call.reply.send(None).unwrap();
    response(socket, 204);
}

#[test]
fn speech_accepts_no_device_or_live_mode_from_the_caller() {
    let p = sample();
    let mut cmd = json!({"action":"smart_toggle_stt","value":"true"});
    assert!(matches!(parse(&cmd, &p, 0), Ok(Command::Speech(_))));
    cmd["live"] = json!(true);
    assert!(parse(&cmd, &p, 0).is_err());
    cmd.as_object_mut().unwrap().remove("live");
    cmd["device"] = json!(2);
    assert!(parse(&cmd, &p, 0).is_err());
}

#[path = "../audio/streams/transport.rs"]
mod stream_transport;

#[path = "../live/transport.rs"]
mod source_transport;

#[path = "../spotify/transport.rs"]
mod spotify_transport;

#[path = "../controls/transport.rs"]
mod midi_transport;

#[path = "../recording/transport.rs"]
mod recording_transport;

#[path = "../obs/transport.rs"]
mod obs_transport;

#[path = "playback/transport.rs"]
mod playback_transport;

#[path = "../rtmp/transport.rs"]
mod publisher_transport;

#[path = "../transpose/transport.rs"]
mod transpose_transport;

#[test]
fn transport_settings_reject_invalid_targets_before_dispatch() {
    let p = sample();
    let parse_command = |v: V| parse(&v, &p, 0);
    for args in [
        json!({"action":"mark_active_as_played","value":2}),
        json!({"action":"change_draw_zoom","size":99}),
        json!({"action":"change_draw_zoom","size":401}),
        json!({"action":"change_draw_zoom","x":-1}),
        json!({"action":"change_draw_zoom","y":101}),
        json!({"action":"change_draw_zoom","size":"150"}),
        json!({"action":"set_timeline_time","seconds":-1}),
        json!({"action":"set_timeline_time","seconds":86401}),
        json!({"action":"start_timeline","path":"no"}),
    ] {
        assert!(parse_command(args.clone()).is_err(), "{args}");
    }
    assert_eq!(
        parse_command(json!({"action":"change_draw_zoom","size":200})).unwrap(),
        Command::DrawZoom(200., 50., 50.)
    );
    assert_eq!(
        parse_command(json!({"action":"mark_active_as_played"})).unwrap(),
        Command::Played(None)
    );
    assert_eq!(
        parse_command(json!({"action":"set_timeline_time","seconds":1.234})).unwrap(),
        Command::Timeline(crate::timeline::Transport::Seek(1234))
    );
}

#[test]
fn project_queries_return_played_status_without_private_row_fields() {
    let mut p = sample();
    p.interchange_data = Some(Arc::new(json!({
        "entries":{(p.shows[1].key.clone()):{"entry":{"played":true,"notes":"private row notes"}}}
    })));
    let one = library("get_project", &json!({}), &p, 0).unwrap();
    let all = library("get_projects", &json!({}), &p, 0).unwrap();
    assert_eq!(one, all["active"]);
    assert_eq!(one["shows"][0]["played"], false);
    assert_eq!(one["shows"][1]["played"], true);
    assert!(!one.to_string().contains("private row notes"));
}

#[test]
fn output_api_rejects_ambiguous_targets_and_legacy_payloads() {
    let p = sample();
    for bad in [
        json!({"action":"change_output_style","outputId":""}),
        json!({"action":"change_output_style","outputID":"audience","styleId":"key"}),
        json!({"action":"change_stage_output_layout","output":"stage","stageLayoutId":"default"}),
        json!({"action":"change_output_style","id":"contrast"}),
        json!({"action":"change_output_style","styleId":null}),
        json!({"action":"change_output_style","styleOutputs":["audience"]}),
        json!({"action":"id_select_output_style","styleId":"key"}),
        json!({"action":"change_stage_output_layout","stageLayoutId":12}),
        json!({"action":"change_stage_output_layout","stageLayoutId":"follow","outputId":false}),
    ] {
        assert!(parse(&bad, &p, 0).is_err(), "{bad}");
    }
    for r in [
        json!({"action":"change_output_style"}),
        json!({"action":"change_output_style","styleId":""}),
    ] {
        assert!(matches!(parse(&r,&p,0).unwrap(),Command::OutputStyle(None,s) if s=="original"));
    }
}

#[test]
fn icecast_toggle_supports_explicit_state_but_never_a_remote_mount() {
    let p = sample();
    assert!(matches!(
        parse(&json!({"action":"toggle_icecast"}), &p, 0),
        Ok(Command::Icecast(None))
    ));
    for value in [json!(true), json!("true"), json!(false), json!("false")] {
        let expected = value == true || value == "true";
        assert_eq!(
            parse(&json!({"action":"toggle_icecast","value":value}), &p, 0).unwrap(),
            Command::Icecast(Some(expected))
        );
    }
    for field in ["url", "value", "mount", "password", "id"] {
        assert!(parse(&json!({"action":"toggle_icecast",field:"other"}), &p, 0).is_err());
    }
}

#[path = "remote_tests.rs"]
mod remote_connection;
