//! Exercise the controller bridge using the real dispatch path and an
//! ephemeral loopback listener. Only compiled for tests.
use super::{
    command::{Command, parse},
    tests::{PASSWORD, WAIT, connection, read},
    wire::Server,
};
use crate::{Desk, Project, V, json};
use gpui::{Context, Window};
use std::time::Instant;
use tungstenite::{Message, client};

#[test]
fn action_names_and_ids_survive_authentication_without_forwarding_secrets() {
    let api = Server::start(0, PASSWORD).unwrap();
    let addr = format!("ws://127.0.0.1:{}/", api.port);
    let (mut client, _) = client(addr.as_str(), connection(&api)).unwrap();
    let mut p = Project::empty();
    p.interchange_data = Some(std::sync::Arc::new(
        json!({"manifest":{"actions":{"b":{"name":"Blackout","triggers":["clear_slide"]}}}}),
    ));
    for request in [
        json!({"action":"name_run_action","value":"Blackout"}),
        json!({"action":"run_action","id":"b"}),
        json!({"action":"toggle_action","id":"b","value":false}),
    ] {
        let mut envelope = request.clone();
        envelope["auth"] = json!(PASSWORD);
        client.send(Message::text(envelope.to_string())).unwrap();
        let call = api.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, request);
        assert!(matches!(parse(&call.data, &p, 0), Ok(Command::Macro(_))));
        call.reply.send(Some(json!({"ok":true}))).unwrap();
        assert_eq!(read(&mut client), r#"{"ok":true}"#);
    }
    for body in [
        json!({"action":"run_action","id":"a","path":"/file"}),
        json!({"action":"toggle_action","id":"a","value":null}),
        json!({"action":"name_run_action","index":1}),
    ] {
        assert!(parse(&body, &p, 0).is_err());
    }
}

impl Desk {
    pub(crate) fn macro_test_api(&mut self, start: bool, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        if start {
            assert!(self.api.server.is_none());
            self.api.server = Some(Server::start(0, PASSWORD).unwrap());
            self.api.generation = self.api.generation.wrapping_add(1);
        } else {
            self.api.stop(w, cx);
        }
    }
    pub(crate) fn macro_test_request(
        &mut self,
        data: &V,
        queued: Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<V>> {
        self.dispatch_request(data, Some(queued), w, cx)
    }
}
