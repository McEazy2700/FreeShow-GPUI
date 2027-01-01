//! Included from api::tests for the private loopback test connection.
use super::{Command, PASSWORD, Server, WAIT, http, parse, response, sample};
use serde_json::json;

#[test]
fn starting_playback_requires_authentication_and_post() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let project = sample();
    for command in [
        json!({"action":"start_playlist","id":"show","channelId":"deck_b"}),
        json!({"action":"name_start_playlist","value":"Arrival"}),
        json!({"action":"play_audio","id":"local"}),
        json!({"action":"start_audio_effect","id":"local"}),
        json!({"action":"play_media","id":"local","data":{"loop":false,"muted":true}}),
    ] {
        let target = format!("/?action={}", command["action"].as_str().unwrap());
        response(http(port, "GET", &target, &auth, ""), 405);
        let body = command.to_string();
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &headers, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, command);
        assert!(matches!(
            parse(&call.data, &project, 0).unwrap(),
            Command::StartPlayback(_)
        ));
        call.reply.send(None).unwrap();
        response(socket, 204);
    }
}
