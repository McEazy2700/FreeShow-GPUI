//! Disposable authenticated loopback only. No worker opens a video source.
use super::{Command, Desk, PASSWORD, Server, WAIT, http, parse, response, sample};
use gpui::{Context, Window};
use serde_json::{Value, json};
use std::time::Instant;

#[test]
fn live_controls_require_post_and_cannot_route_to_device_names() {
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let project = sample();
    for body in [
        json!({"action":"start_camera","id":crate::show::id()}),
        json!({"action":"start_screen","id":crate::show::id(),"outputId":"audience"}),
        json!({"action":"show_live_source","type":"ndi","id":crate::show::id()}),
    ] {
        let target = format!("/?action={}", body["action"].as_str().unwrap());
        response(http(port, "GET", &target, &auth, ""), 405);
        let text = body.to_string();
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            text.len()
        );
        response(http(port, "POST", "/", &headers, &text), 401);
        assert!(server.rx.try_recv().is_err());
        let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &text);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, body);
        assert!(matches!(
            parse(&call.data, &project, 0).unwrap(),
            Command::LiveSource(_)
        ));
        call.reply.send(None).unwrap();
        response(socket, 204);
        for key in [
            "deviceId", "address", "path", "url", "handle", "index", "camera", "audio",
        ] {
            let mut invalid = body.clone();
            invalid[key] = json!("untrusted");
            assert!(parse(&invalid, &project, 0).is_err());
        }
    }
}

impl Desk {
    pub(crate) fn exercise_live_controller(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(self.api.server.is_none());
        self.api.server = Some(Server::start(0, &crate::show::id()).unwrap());
        self.exercise_preview_routes(w, cx);
        self.api.server = None;
    }
    pub(crate) fn deliver_source(
        &mut self,
        request: &Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dispatch_request(request, Some(Instant::now()), w, cx)
            .is_ok()
    }
}
