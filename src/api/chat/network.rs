use crate::api::chat::Log;
use crate::api::{
    tests::{PASSWORD, WAIT, connection, http, read, response},
    wire::Server,
};
use serde_json::{Value as V, json};
use std::time::Instant;
use tungstenite::{Message, client::client};
#[test]
fn raw_and_socket_io_chat_events_are_auth_only_and_do_not_replay() {
    let server = Server::start(0, PASSWORD).unwrap();
    let url = format!("ws://127.0.0.1:{}/", server.port);
    let (mut raw, _) = client(url.as_str(), connection(&server)).unwrap();
    let engine = format!("{url}socket.io/?EIO=4&transport=websocket");
    let (mut socket, _) = client(engine.as_str(), connection(&server)).unwrap();
    assert!(read(&mut socket).starts_with('0'));
    let mut log = Log::default();
    assert!(
        log.send("Before authentication", |v| server.publish(v))
            .is_err()
    );
    raw.send(Message::text(json!({"action":"send_chat_message","text":"Go?","options":["Wait","Go"],"id":"cue2","auth":PASSWORD}).to_string())).unwrap();
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert!(call.data.get("auth").is_none() && call.chat_waiter.is_none());
    let ack = log
        .receive(&call.data, None, false, Instant::now())
        .unwrap();
    call.reply.send(Some(ack.clone())).unwrap();
    assert_eq!(serde_json::from_str::<V>(&read(&mut raw)).unwrap(), ack);
    let key = log.entries[0].key;
    let delivery = log
        .respond(key, 1, Instant::now(), |v| server.publish(v))
        .unwrap();
    assert_eq!(delivery.clients, 1);
    let reply = serde_json::from_str::<V>(&read(&mut raw)).unwrap();
    assert_eq!(reply["action"], "chat_response");
    assert_eq!(reply["data"]["value"], "Go");
    assert_eq!(reply["data"]["messageId"], "cue2");
    socket
        .send(Message::text(format!("40{}", json!({"password":PASSWORD}))))
        .unwrap();
    assert!(read(&mut socket).starts_with("40{"));
    socket
        .send(Message::text(format!(
            "42{}",
            json!(["data",{"action":"get_state"}])
        )))
        .unwrap();
    let call = server.rx.recv_timeout(WAIT).unwrap();
    call.reply.send(None).unwrap();
    let delivery = log.send("Operator note", |v| server.publish(v)).unwrap();
    assert_eq!(delivery.accepted, 2);
    let incoming = read(&mut socket);
    let engine = serde_json::from_str::<V>(incoming.strip_prefix("42").unwrap()).unwrap();
    let raw = serde_json::from_str::<V>(&read(&mut raw)).unwrap();
    assert_eq!(engine[0], "chat_message");
    assert_eq!(raw["action"], "chat_message");
    assert_eq!(raw["data"], engine[1]);
    assert_eq!(engine[1]["text"], "Operator note");
    assert_eq!(engine[1]["direction"], "outgoing");
    assert_eq!(engine[1]["sender"], "FreeShow");
}
#[test]
fn rest_choice_wait_does_not_block_transport_and_returns_only_its_own_response() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let text =
        json!({"action":"send_chat_message","id":"s1","text":"Ready?","options":["Ready","Wait"]})
            .to_string();
    let headers = format!(
        "Authorization: Bearer {PASSWORD}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n",
        text.len()
    );
    let socket = http(port, "POST", "/", &headers, &text);
    let call = server.rx.recv_timeout(WAIT).unwrap();
    let mut log = Log::default();
    let ack = log
        .receive(
            &call.data,
            Some(call.chat_waiter.unwrap()),
            false,
            Instant::now(),
        )
        .unwrap();
    call.reply.send(Some(ack)).unwrap();
    let busy = http(port, "POST", "/", &headers, &text);
    assert_eq!(response(busy, 429)["status"], 429);
    let state = http(
        port,
        "GET",
        "/?action=get_state",
        &format!("Authorization: Bearer {PASSWORD}\r\n"),
        "",
    );
    let query = server.rx.recv_timeout(WAIT).unwrap();
    assert!(query.chat_waiter.is_none());
    query.reply.send(Some(json!({"active":true}))).unwrap();
    assert_eq!(response(state, 200)["active"], true);
    let key = log.entries[0].key;
    let answer = log
        .respond(key, 0, Instant::now(), |v| server.publish(v))
        .unwrap();
    assert_eq!(answer.accepted, 1);
    let reply = response(socket, 200);
    assert_eq!(reply["messageId"], "s1");
    assert_eq!(reply["value"], "Ready");
    assert!(reply["timestamp"].is_i64());
}
