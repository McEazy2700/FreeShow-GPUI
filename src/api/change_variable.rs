//! Only the authenticated operator API reaches this branch. Nothing in the
//! request becomes a project variable definition, dynamic field or action.
use crate::{Desk, V};
use anyhow::Result;

impl Desk {
    pub(super) fn api_change_variable(&mut self, data: &V) -> Result<()> {
        self.change_local_variable(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Project, Selection, Show,
        api::{
            tests::{PASSWORD, WAIT, connection, read},
            wire::Server,
        },
        json,
    };
    use gpui::{Context, Window};
    use std::sync::Arc;
    use tungstenite::{Message, client};

    #[test]
    fn operation_key_survives_authentication_but_cannot_authorize_a_write() {
        let server = Server::start(0, PASSWORD).unwrap();
        let address = format!("ws://127.0.0.1:{}/", server.port);
        let open = || client(address.as_str(), connection(&server)).unwrap().0;
        let mut denied = open();
        let command = json!({"action":"change_variable","id":"score","key":PASSWORD});
        denied.send(Message::text(command.to_string())).unwrap();
        let answer = serde_json::from_str::<V>(&read(&mut denied)).unwrap();
        assert_eq!(answer["status"], 401);
        assert!(server.rx.try_recv().is_err());

        let mut socket = open();
        let mut command = json!({"action":"change_variable","id":"score","key":"increment"});
        let expected = command.clone();
        command["auth"] = json!(PASSWORD);
        socket.send(Message::text(command.to_string())).unwrap();
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, expected);
        call.reply.send(None).unwrap();

        // A misspelled operation must not silently turn into a toggle.
        command["key"] = json!("incr");
        socket.send(Message::text(command.to_string())).unwrap();
        let answer = serde_json::from_str::<V>(&read(&mut socket)).unwrap();
        assert_eq!(answer["status"], 400);
        assert!(server.rx.try_recv().is_err());
    }

    impl Desk {
        pub(crate) fn change_variable_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
            assert!(crate::operator::DATA.get().is_some());
            assert!(!self.locked && self.api.server.is_none());
            let saved = (
                self.selection.clone(),
                self.screen.clone(),
                self.page,
                self.undo.clone(),
                self.redo.clone(),
            );
            let mut project = Project::empty();
            let show = Arc::new(Show::new(
                "Local controls",
                &[
                    ("Counter", "Count {$count}"),
                    ("Message", "Guest {$visitor}"),
                ],
            ));
            project.shows[0] = show.clone();
            project.interchange_data = Some(Arc::new(json!({"manifest":{
                "project":{"id":"test"},
                "variables":{
                    "n":{"type":"number","name":"Count","number":4,"step":2},
                    "t":{"type":"text","name":"Visitor","enabled":true,"text":"Alex"}
                }
            }})));
            self.selection = Selection {
                project,
                show: 0,
                cue: 0,
            };
            self.undo.clear();
            self.redo.clear();
            self.screen.take(&show, 0);
            self.refresh_values(true);
            let live = self.screen.position.clone();
            let add = json!({"action":"change_variable","id":"n","key":"increment"});
            self.page = "Edit";
            assert!(self.api_request(&add, w, cx).is_err());
            self.page = "Show";
            self.locked = true;
            assert!(self.api_request(&add, w, cx).is_err());
            self.locked = false;
            assert_eq!(self.undo.len(), 0);
            assert_eq!(self.screen.current.as_ref().unwrap().text, "Count 4");
            assert!(self.api_request(&add, w, cx).unwrap().is_none());
            assert_eq!(self.screen.current.as_ref().unwrap().text, "Count 6");
            assert_eq!(self.undo.len(), 1);
            let before = self.undo.clone().pop().unwrap();
            assert_eq!(
                before.project.interchange_data.as_deref().unwrap()["manifest"]["variables"]["n"]["number"],
                4
            );

            let text =
                json!({"action":"change_variable","name":"Visitor","key":"text","value":"Maya"});
            for _ in 0..2 {
                assert!(self.api_request(&text, w, cx).unwrap().is_none());
            }
            assert_eq!(
                self.undo.len(),
                2,
                "A repeated value must not fill undo history"
            );
            assert_eq!(self.screen.next.as_ref().unwrap().text, "Guest Maya");
            assert_eq!(self.screen.position, live);
            let row = self
                .api_request(&json!({"action":"get_variable","id":"t"}), w, cx)
                .unwrap()
                .unwrap();
            assert_eq!(row["data"]["value"], "Maya");
            (self.selection, self.screen, self.page, self.undo, self.redo) = saved;
            self.writer.enqueue(self.project());
            self.sync(cx);
        }
    }
}
