//! Loopback only. The fake desk verifies routing and never calls a recorder.
use super::{Command, PASSWORD, Server, WAIT, http, parse, response, sample};
use serde_json::json;
use std::time::Instant;

#[test]
fn device_commands_require_authenticated_post_and_carry_a_trusted_arrival_time() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let project = sample();
    for command in [
        json!({"action":"start_output_recording","id":"audience"}),
        json!({"action":"stop_output_recording"}),
        json!({"action":"start_microphone","id":"main","name":"Test"}),
        json!({"action":"stop_microphone","id":"main"}),
        json!({"action":"toggle_audio_recording","value":true}),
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
        let before = Instant::now();
        let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert!((before..=Instant::now()).contains(&call.queued_at()));
        assert_eq!(call.data, command);
        assert!(matches!(
            parse(&call.data, &project, 0).unwrap(),
            Command::Recording(_)
        ));
        call.reply.send(None).unwrap();
        response(socket, 204);
        for key in [
            "path",
            "file",
            "device",
            "callbackUrl",
            "monitor",
            "queued",
            "url",
            "data",
        ] {
            let mut invalid = command.clone();
            invalid[key] = json!("untrusted");
            assert!(parse(&invalid, &project, 0).is_err());
        }
    }
}
