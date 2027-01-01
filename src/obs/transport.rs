//! Private loopback API harness. Never opens an OBS connection.
use super::{Command, PASSWORD, Server, WAIT, http, parse, response, sample};
use serde_json::json;
#[test]
fn obs_actions_require_authenticated_post_and_never_accept_connection_details() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let project = sample();
    for command in [
        json!({"action":"obs_set_scene","id":"House"}),
        json!({"action":"obs_start_livestream"}),
        json!({"action":"obs_stop_livestream"}),
        json!({"action":"obs_start_recording"}),
        json!({"action":"obs_stop_recording"}),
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
            Command::Obs(_)
        ));
        call.reply.send(None).unwrap();
        response(socket, 204);
        let mut invalid = command;
        invalid["address"] = json!("ignored");
        assert!(parse(&invalid, &project, 0).is_err());
    }
}
