use super::*;
use crate::{Cmd, Selection};

fn linked() -> Show {
    let mut s = Show::new("Example", &[("Opening", "First"), ("Page", "Detail")]);
    let a = s.cues[0].id.clone();
    let b = s.cues[1].id.clone();
    let parent = &mut s.data["slides"][&a];
    parent["children"] = json!([[b,{"extra":31}]]);
    parent["notes"] = json!("Operator secret");
    parent["items"][0]["lines"][0]["text"] = json!([{"value":"Fir","style":"color:#eedd88;"},{"value":"st","style":"font-size:72px;","extra":"kept"}]);
    parent["items"][0]["lines"][0]["chords"] =
        json!([{"id":"stable","pos":0,"key":"D","extra":true}]);
    s.order().pop();
    let mut second = s.order()[0].clone();
    second["color"] = json!("#5500aa");
    second["children"][&b]["extra"] = json!(2);
    s.order().push(second);
    s.data["layouts"]["other"] = json!({"name":"Other","slides":[{"id":a}]});
    s.compile().unwrap();
    s
}
fn template() -> V {
    json!({"name":"Soft","id":"soft","items":[{"lines":[{"text":[{"style":"font-size:52px;color:#ff8800;","value":"never copied"}]}]}]})
}
fn project() -> Project {
    let mut p = Project::empty();
    p.shows = vec![Arc::new(linked())];
    p
}
fn run(p: &Project, data: V) -> Result<Option<Change>> {
    prepare(p, 0, parse(&data)?.request, &Library::default())
}

impl Desk {
    pub(crate) fn exercise_content_api(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        assert!(!self.locked && self.api.server.is_none());
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.page,
            std::mem::take(&mut self.undo),
            std::mem::take(&mut self.redo),
            self.advance_on_end,
            std::mem::take(&mut self.templates),
        );
        let p = project();
        let original = p.shows[0].clone();
        self.selection = Selection {
            project: p,
            show: 0,
            cue: 2,
        };
        self.page = "Show";
        self.screen = Default::default();
        self.templates.add_content_fixture(template());
        self.changed(w, cx);
        self.screen.take(&original, 2);
        let live = self.screen.current.clone().unwrap();
        let current = self.writer.revision();
        let plain = self
            .api_request(&json!({"action":"get_plain_text"}), w, cx)
            .unwrap()
            .unwrap();
        let text = plain["data"]["value"]
            .as_str()
            .unwrap()
            .replace("First", "Changed");
        let edit = json!({"action":"set_plain_text","id":"active","value":text,"expectedRevision":current});
        self.locked = true;
        assert!(self.api_request(&edit, w, cx).is_err());
        self.locked = false;
        self.page = "Edit";
        assert!(self.api_request(&edit, w, cx).is_err());
        self.page = "Show";
        self.advance_on_end = true;
        assert!(self.api_request(&edit, w, cx).is_err());
        self.advance_on_end = false;
        self.editor.styled = true;
        assert!(self.api_request(&edit, w, cx).is_err());
        self.editor.styled = false;
        assert_eq!(self.undo.len(), 0);
        assert!(self.api_request(&edit, w, cx).unwrap().is_none());
        assert_eq!(self.cue().text.as_ref(), "Changed");
        assert_eq!(self.selection.cue, 2);
        assert!(self.api_request(&edit, w, cx).is_err());
        assert_eq!(self.undo.len(), 1);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().data, original.data);
        self.handle(Cmd::Undo(true), w, cx);
        let list = self
            .api_request(&json!({"action":"get_templates"}), w, cx)
            .unwrap()
            .unwrap();
        assert_eq!(list["data"][0]["id"], "soft");
        self.api_request(&json!({"action":"set_template","id":"soft"}), w, cx)
            .unwrap();
        assert_eq!(self.cue().layers[0].fg, 0xff8800);
        self.api_request(
            &json!({"action":"create_show","name":"New","text":"Welcome"}),
            w,
            cx,
        )
        .unwrap();
        let id = self.project().shows[1].key.clone();
        self.api_request(
            &json!({"action":"set_show","id":id,"value":"{\"name\":\"Renamed\"}"}),
            w,
            cx,
        )
        .unwrap();
        assert_eq!(self.project().shows[1].name(), "Renamed");
        assert_eq!(self.undo.len(), 4);
        assert_eq!((self.selection.show, self.selection.cue), (0, 2));
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.project().shows[1].name(), "New");
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.project().shows.len(), 1);
        (
            self.selection,
            self.screen,
            self.page,
            self.undo,
            self.redo,
            self.advance_on_end,
            self.templates,
        ) = saved;
        self.changed(w, cx);
        self.sync(cx);
    }
}
