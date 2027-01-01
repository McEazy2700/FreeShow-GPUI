//! Loaded from api::tests to reuse the private loopback test connection.
use super::{Command, PASSWORD, Server, WAIT, http, parse, response, sample};
use serde_json::json;

#[test]
fn chord_mutations_require_an_authenticated_post() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let p = sample();
    for command in [
        json!({"action":"transpose_show_up","id":"active"}),
        json!({"action":"transpose_show_down","id":p.shows[1].key}),
    ] {
        let body = command.to_string();
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &headers, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let headers = format!("Authorization: Bearer {PASSWORD}\r\n{headers}");
        let socket = http(port, "POST", "/", &headers, &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, command);
        assert!(matches!(
            parse(&call.data, &p, 0).unwrap(),
            Command::Transpose(_)
        ));
        call.reply.send(None).unwrap();
        response(socket, 204);
    }
}
