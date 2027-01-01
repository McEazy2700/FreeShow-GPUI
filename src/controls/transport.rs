//! Loaded from api::tests, with an ephemeral IPv4 loopback socket only.
use super::{
    Command, Desk, PASSWORD, Server, WAIT, client, connection, http, parse, response, sample,
};
use gpui::{Context, Window};
use serde_json::{Value, json};
use std::time::Instant;
use tungstenite::Message;

#[test]
fn send_midi_is_authenticated_post_or_websocket_only() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let data = json!({"action":"send_midi","output":"Mock","type":"control","values":{"channel":16,"controller":119,"value":0}});
    let body = data.to_string();
    let headers = format!(
        "Content-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    response(http(port, "GET", "/?action=send_midi", &auth, ""), 405);
    response(http(port, "POST", "/", &headers, &body), 401);
    assert!(server.rx.try_recv().is_err());
    let (mut socket, _) = client(
        format!("ws://127.0.0.1:{}/", server.port),
        connection(&server),
    )
    .unwrap();
    let mut frame = data.clone();
    frame["token"] = json!(PASSWORD);
    socket.send(Message::text(frame.to_string())).unwrap();
    let call = server.rx.recv_timeout(WAIT).unwrap();
    assert_eq!(call.data, data);
    let Command::Midi(request) = parse(&call.data, &sample(), 0).unwrap() else {
        panic!("wrong route")
    };
    assert_eq!(request.event.bytes().unwrap(), [0xbf, 119, 0]);
    call.reply.send(None).unwrap();
}
impl Desk {
    pub(crate) fn exercise_midi(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(self.api.server.is_none());
        let secret = crate::show::id();
        self.api.server = Some(Server::with_rest(0, &secret).unwrap());
        self.exercise_midi_desk(w, cx, &secret);
        self.api.server = None;
    }
    pub(crate) fn midi_post(
        &mut self,
        request: &Value,
        w: &mut Window,
        cx: &mut Context<Self>,
        secret: &str,
    ) {
        let server = self.api.server.as_ref().unwrap();
        let body = request.to_string();
        let h = format!(
            "Authorization: Bearer {secret}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        let socket = http(server.rest_port.unwrap(), "POST", "/", &h, &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(&call.data, request);
        let result = self
            .dispatch_request(&call.data, Some(call.queued_at()), w, cx)
            .unwrap();
        assert!(result.is_none());
        call.reply.send(result).unwrap();
        response(socket, 204);
    }
    pub(crate) fn midi_attempt(
        &mut self,
        request: &Value,
        queued: Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dispatch_request(request, Some(queued), w, cx).is_ok()
    }
}
