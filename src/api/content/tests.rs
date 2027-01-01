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

#[test]
fn edits_linked_sources_without_touching_the_layout_or_notes() {
    let p = project();
    let old = &p.shows[0];
    let canonical = plain::render(old).unwrap();
    assert!(!canonical.contains("Operator secret"));
    let edit = |text: &str| run(&p, json!({"action":"set_plain_text", "value":text}));
    assert!(edit(&canonical).unwrap().is_none());
    assert!(edit(&canonical.replacen("Detail", "Only once", 1)).is_err());
    assert!(edit("[Opening]\nFirst").is_err());
    let next = edit(&canonical.replace("First", "Changed"))
        .unwrap()
        .unwrap()
        .show;
    assert_eq!(next.key, old.key);
    assert_eq!(next.data["layouts"], old.data["layouts"]);
    assert_eq!(next.cues[2].text.as_ref(), "Changed");
    assert_eq!(next.cues[0].id, next.cues[2].id);
    let a = &next.data["slides"][&next.cues[0].id];
    assert_eq!(a["children"][0][1]["extra"], 31);
    assert_eq!(a["notes"], "Operator secret");
    assert_eq!(a["items"][0]["lines"][0]["chords"][0]["id"], "stable");
    let appended = edit(&format!("{canonical}\n\n[End]\nLast"))
        .unwrap()
        .unwrap()
        .show;
    assert_eq!(appended.cues.len(), 5);
    assert_eq!(appended.cues[4].text.as_ref(), "Last");
    assert_eq!(
        appended.data["layouts"]["other"],
        old.data["layouts"]["other"]
    );
}

#[test]
fn language_and_frontmost_box_are_matched_explicitly() {
    let mut p = project();
    let s = Arc::make_mut(&mut p.shows[0]);
    let id = s.cues[0].id.clone();
    let mut box2 = crate::show::make_item("More");
    box2["language"] = json!("es");
    s.data["slides"][&id]["items"]
        .as_array_mut()
        .unwrap()
        .push(box2);
    s.compile().unwrap();
    let text = plain::render(s).unwrap();
    assert!(text.contains("[#1:es]\nMore"));
    let edit = |body: String| run(&p, json!({"action":"set_plain_text","value":body}));
    assert!(edit(text.replace("[#1:es]", "[#1]")).is_err());
    let next = edit(text.replace("More", "Más")).unwrap().unwrap().show;
    let boxes = &next.data["slides"][&id]["items"];
    assert_eq!(boxes[1]["lines"][0]["text"][0]["value"], "Más");
    assert_eq!(boxes[0], p.shows[0].data["slides"][&id]["items"][0]);
}

#[test]
fn create_and_explicit_overwrite_preserve_distinct_names_ids_and_categories() {
    let mut p = project();
    p.interchange_data = Some(Arc::new(
        json!({"manifest":{"categories":{"local":{"name":"Local"},"old":{"archived":true}}}}),
    ));
    let mut data = json!({"action":"create_show","name":"Example","text":"[Opening]\nWelcome\n\n[Ending]\nBye","category":"local"});
    let added = run(&p, data.clone()).unwrap().unwrap();
    assert_eq!(added.index, 1);
    assert_eq!(added.show.name(), "Example (2)");
    assert_eq!(added.show.data["category"], "local");
    assert_eq!(added.show.cues.len(), 2);
    assert_ne!(added.show.key, p.shows[0].key);
    data["category"] = json!("old");
    assert!(run(&p, data.clone()).is_err());
    data["category"] = json!("local");
    data["overwrite"] = json!(true);
    assert!(run(&p, data.clone()).is_err());
    data["text"] = json!(
        plain::render(&p.shows[0])
            .unwrap()
            .replace("Detail", "Changed")
    );
    let edit = run(&p, data.clone()).unwrap().unwrap();
    assert_eq!(edit.index, 0);
    assert_eq!(edit.show.key, p.shows[0].key);
    assert_eq!(edit.show.cues[1].text.as_ref(), "Changed");
    p.shows.push(Arc::new(linked()));
    assert!(run(&p, data).is_err());
}

#[test]
fn projection_round_trip_keeps_unpublished_data_and_rejects_arbitrary_json() {
    let p = project();
    let mut projected = crate::api::snapshot::library("get_show", &json!({}), &p, 0).unwrap();
    let edit = |v: &V| {
        run(
            &p,
            json!({"action":"set_show","id":"active","value":v.to_string()}),
        )
    };
    assert!(edit(&projected).unwrap().is_none());
    let id = &p.shows[0].cues[0].id;
    projected["slides"][id]["items"][0]["lines"][0]["text"][0]["value"] = json!("Altered");
    projected["meta"] = json!({"author":"Local"});
    let next = edit(&projected).unwrap().unwrap().show;
    assert_eq!(next.cues[2].text.as_ref(), "Altered");
    assert_eq!(next.data["meta"]["author"], "Local");
    assert_eq!(next.data["slides"][id]["notes"], "Operator secret");
    assert_eq!(next.data["layouts"], p.shows[0].data["layouts"]);
    for doc in [
        json!({"media":{}}),
        json!({"meta":{"notes":"hidden"}}),
        json!({"slides":{(id):{"actions":[]}}}),
        json!({"slides":{(id):{"children":[]}}}),
        json!({"slides":{(id):{"items":[{"src":"/secret","lines":[]}]}}}),
        json!({"slides":{"missing":{"items":[]}}}),
        json!({"layouts":{}}),
        json!({"settings":{"activeLayout":"other"}}),
    ] {
        assert!(edit(&doc).is_err(), "{doc}");
    }
}

#[test]
fn protected_lines_legacy_children_alternate_occurrences_and_projects_block_edits() {
    for i in 0..7 {
        let mut p = project();
        let s = Arc::make_mut(&mut p.shows[0]);
        let id = s.cues[0].id.clone();
        let raw = plain::render(s)
            .unwrap()
            .replace("Detail", "Change")
            .replace("First", "New");
        match i {
            0 => s.data["layouts"]["other"]["slides"][0]["locked"] = json!(true),
            1 => s.data["slides"][&id]["children"][0][1]["readOnly"] = json!(true),
            2 => s.data["slides"][&id]["items"][0]["lines"][0]["text"][0]["locked"] = json!(true),
            3 => s.data["readOnly"] = json!(true),
            4 => s.data["slides"][&id]["items"][0]["lines"][0]["text"] = json!(false),
            5 => {
                p.interchange_data = Some(Arc::new(json!({"manifest":{"project":{"locked":true}}})))
            }
            _ => p.shows.push(p.shows[0].clone()),
        }
        assert!(
            run(&p, json!({"action":"set_plain_text","value":raw})).is_err(),
            "case {i}"
        );
    }
}

#[test]
fn content_bounds_ids_and_literal_text_are_validated() {
    let p = project();
    for v in [
        json!({"action":"set_plain_text","value":"x".repeat(8192)}),
        json!({"action":"create_show","text":"{speaker_notes}"}),
        json!({"action":"create_show","text":"[Intro]\nWelcome\n---\nsecret"}),
        json!({"action":"create_show","text":"[A]\nSlide\n\n".repeat(513)}),
        json!({"action":"create_show","text":"Title","overwrite":true}),
        json!({"action":"create_show","name":"Duplicate","text":"Text","overwrite":"false"}),
        json!({"action":"create_show","text":"Here","expectedRevision":1.5}),
        json!({"action":"set_show","id":"active","value":{"name":"\u{0000}"}}),
        json!({"action":"set_show","id":"active","value":{"name":"new"},"path":"/file"}),
        json!({"action":"set_template","id":"../private"}),
    ] {
        assert!(run(&p, v).is_err());
    }
}

#[test]
fn only_unique_local_visual_templates_can_be_applied() {
    let p = project();
    let mut library = Library::default();
    let mut extra = template();
    extra["id"] = json!("asset");
    extra["settings"]["backgroundPath"] = json!("/secret");
    library.add_content_fixture(extra);
    library.add_content_fixture(template());
    let list = library.api_templates().unwrap();
    assert!(!list.to_string().contains("secret"));
    assert!(library.apply_api_template("asset", &p.shows[0]).is_err());
    let next = prepare(&p, 0, Request::Template("soft".into()), &library)
        .unwrap()
        .unwrap()
        .show;
    assert_eq!(next.cues[0].text.as_ref(), "First");
    assert_eq!(next.cues[0].layers[0].fg, 0xff8800);
    assert_eq!(next.data["layouts"], p.shows[0].data["layouts"]);
    library.add_content_fixture(template());
    assert!(library.apply_api_template("soft", &p.shows[0]).is_err());
}

#[test]
fn content_commands_require_authenticated_post() {
    use crate::api::{
        command,
        tests::{PASSWORD, WAIT, http, response},
        wire::Server,
    };
    let server = Server::with_rest(0, PASSWORD).unwrap();
    let port = server.rest_port.unwrap();
    let auth = format!("Authorization: Bearer {PASSWORD}\r\n");
    let p = project();
    for cmd in [
        json!({"action":"set_show","id":"active","value":{"name":"Renamed"}}),
        json!({"action":"set_plain_text","value":"Text"}),
        json!({"action":"create_show","text":"Slide","expectedRevision":42}),
        json!({"action":"set_template","id":"local"}),
    ] {
        let target = format!("/?action={}", cmd["action"].as_str().unwrap());
        response(http(port, "GET", &target, &auth, ""), 405);
        let body = cmd.to_string();
        let headers = format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        response(http(port, "POST", "/", &headers, &body), 401);
        assert!(server.rx.try_recv().is_err());
        let socket = http(port, "POST", "/", &format!("{auth}{headers}"), &body);
        let call = server.rx.recv_timeout(WAIT).unwrap();
        assert_eq!(call.data, cmd);
        command::parse(&call.data, &p, 0).unwrap();
        call.reply.send(None).unwrap();
        response(socket, 204);
    }
}

#[test]
fn api_cannot_reveal_transparent_or_hidden_text_via_editing() {
    for style in ["opacity:0%;", "visibility:hidden;", "display:none;"] {
        let mut p = project();
        let s = Arc::make_mut(&mut p.shows[0]);
        let id = s.cues[0].id.clone();
        s.data["slides"][&id]["items"][0]["style"] = json!(style);
        s.compile().unwrap();
        assert!(plain::render(s).is_err());
        let mut library = Library::default();
        let mut visual = template();
        visual["items"][0]["style"] = json!("opacity:1;");
        library.add_content_fixture(visual);
        assert!(prepare(&p, 0, Request::Template("soft".into()), &library).is_err());
    }
}
