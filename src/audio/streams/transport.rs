//! The loopback listener returns a synthetic ACK without contacting a stream.
use super::{Command, PASSWORD, Server, WAIT, http, parse, response, sample};
use serde_json::json;

#[test]
fn streams_require_authenticated_post_and_an_opaque_selector() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let project = sample();
    response(
        http(port, "GET", "/?action=start_audio_stream", &auth, ""),
        405,
    );
    let data = json!({"action":"start_audio_stream","id":crate::show::id()});
    let body = data.to_string();
    let headers = format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    response(http(port, "POST", "/", &headers, &body), 401);
    assert!(server.rx.try_recv().is_err());
    let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &body);
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(call.data, data);
    assert!(matches!(
        parse(&call.data, &project, 0).unwrap(),
        Command::AudioStream(_)
    ));
    call.reply.send(None).unwrap();
    response(socket, 204);
    for k in [
        "url",
        "value",
        "path",
        "name",
        "device",
        "volume",
        "channelId",
        "headers",
        "source",
    ] {
        let mut invalid = data.clone();
        invalid[k] = json!("untrusted");
        assert!(parse(&invalid, &project, 0).is_err());
    }
}
