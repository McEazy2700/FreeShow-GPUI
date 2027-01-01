use super::*;
use crate::{Cmd, catalog::drawer};

fn fixture() -> Project {
    let mut first = Show::new("Doors", &[("Agenda", "Reception opens")]);
    first.data["quickAccess"] = json!({"number":"042","tags":["a","b"],"extra":[3]});
    let mut second = Show::new("Check in", &[("Location", "Lobby")]);
    second.data["quickAccess"] = json!({"CCLI":"10","tags":["a"]});
    Project::from_data(json!({
        "project":{"name":"Seminar","id":"seminar","shows":[{"id":"first","type":"show"},{"id":"second","type":"show"}]},
        "shows":{"first":first.data,"second":second.data},
        "tags":{"show":{"a":{"name":"Hôtes","color":"#ffffff","other":3},"b":{"name":"West","color":"#aabbcc"}},"media":{"a":{"name":"Other"}}}
    })).unwrap()
}

#[test]
fn tagged_project_roundtrip_keeps_ids_fields_and_unrelated_tag_tables() {
    let original = fixture();
    let renamed = prepare(&original, 0, Edit::Save(Some("a"), "  Hosts  ", "AABBCC")).unwrap();
    assert_eq!(definitions(&original)["a"]["name"], "Hôtes");
    assert_eq!(
        definitions(&renamed)["a"],
        json!({"name":"Hosts","color":"#aabbcc","other":3})
    );
    let unassigned = prepare(&renamed, 0, Edit::Toggle("a")).unwrap();
    assert!(!assigned(&unassigned.shows[0], "a"));
    assert!(assigned(&unassigned.shows[1], "a"));
    assert_eq!(
        unassigned.shows[0].data["quickAccess"],
        json!({"number":"042","tags":["b"],"extra":[3]})
    );
    let added = prepare(&unassigned, 0, Edit::Save(None, "Training", "#abcdef")).unwrap();
    let key = ids(&added.shows[0]).last().unwrap();
    let linked = prepare(&added, 1, Edit::Toggle(key)).unwrap();
    let roundtrip =
        Project::from_data(serde_json::from_slice(&linked.interchange().unwrap()).unwrap())
            .unwrap();
    assert!(roundtrip.shows.iter().all(|s| assigned(s, key)));
    assert_eq!(definitions(&roundtrip)[key]["color"], "#abcdef");
    let deleted = prepare(&roundtrip, 0, Edit::Delete(key)).unwrap();
    assert!(deleted.shows.iter().all(|s| !assigned(s, key)));
    assert!(definitions(&deleted).get(key).is_none());
    assert_eq!(
        data(&deleted)["manifest"]["tags"]["media"]["a"]["name"],
        "Other"
    );
    assert!(roundtrip.shows.iter().all(|s| assigned(s, key)));
}

#[test]
fn fresh_project_fails_closed_on_bad_input_and_supports_first_tag() {
    let p = Project::empty();
    let p = prepare(&p, 0, Edit::Save(None, "Team", DEFAULT)).unwrap();
    assert_eq!(ids(&p.shows[0]).count(), 1);
    assert!(p.interchange().is_ok());
    for (name, hex) in [
        ("  ", DEFAULT),
        ("tEAM", DEFAULT),
        ("Hall\n7", DEFAULT),
        ("Room", "#ghijkl"),
        ("Info", "#123"),
        ("Private", "##123456"),
    ] {
        assert!(prepare(&p, 0, Edit::Save(None, name, hex)).is_err());
    }
    let mut bad = fixture();
    Arc::make_mut(&mut bad.shows[0]).data["quickAccess"] = json!("malformed");
    assert!(prepare(&bad, 0, Edit::Toggle("b")).is_err());
    Arc::make_mut(bad.interchange_data.as_mut().unwrap())["manifest"]["tags"] = json!([]);
    assert!(prepare(&bad, 1, Edit::Save(None, "Team", DEFAULT)).is_err());
}

#[test]
fn global_change_checks_every_affected_show_and_opaque_project_metadata() {
    for mode in ["show", "entry", "project", "tag", "retained"] {
        let mut p = fixture();
        let d = Arc::make_mut(p.interchange_data.as_mut().unwrap());
        match mode {
            "show" => Arc::make_mut(&mut p.shows[1]).data["locked"] = json!(true),
            "entry" => d["entries"]["second"]["entry"]["locked"] = json!(true),
            "project" => d["manifest"]["project"]["locked"] = json!(true),
            "tag" => d["manifest"]["tags"]["show"]["a"]["locked"] = json!(true),
            _ => d["manifest"]["shows"]["retained"] = json!({"quickAccess":{"tags":["a"]}}),
        }
        assert!(prepare(&p, 0, Edit::Delete("a")).is_err(), "{mode}");
        assert!(
            prepare(&p, 0, Edit::Save(Some("a"), "New name", DEFAULT)).is_err(),
            "{mode}"
        );
        assert!(assigned(&p.shows[0], "a"));
        assert!(assigned(&p.shows[1], "a"));
        if mode != "project" {
            assert!(prepare(&p, 0, Edit::Toggle("b")).is_ok());
        }
    }
}

#[test]
fn tag_scopes_require_every_selection_and_search_is_case_insensitive() {
    let p = fixture();
    let mut scope = Scope {
        doc: p.interchange_data.clone(),
        ..Default::default()
    };
    assert!(!scope.filtered());
    scope.selected.insert("a".into());
    assert!(p.shows.iter().all(|s| scope.matches(s)));
    scope.selected.insert("b".into());
    assert!(scope.matches(&p.shows[0]));
    assert!(!scope.matches(&p.shows[1]));
    let mut header = String::new();
    scope.extend(&p.shows[0], &mut header);
    assert!(header.contains("#hôtes"));
    assert!(header.contains("west"));
    assert!(!header.contains("other"));
}

impl Desk {
    pub(crate) fn exercise_show_tags(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = self.selection.clone();
        let undo = std::mem::take(&mut self.undo);
        let redo = std::mem::take(&mut self.redo);
        let old_lock = self.locked;
        let old_tags = std::mem::take(&mut self.catalog.tags);
        let old_drawer = self.drawer;
        let old_pool = std::mem::take(&mut self.pool);
        self.page = "Show";
        self.drawer = "Shows";
        self.selection.project = fixture();
        self.selection.show = 0;
        self.selection.cue = 0;
        self.changed(w, cx);
        let cmd = |a| Cmd::Pool(drawer::Action::Tags(a));
        self.locked = true;
        self.handle(cmd(Action::Open), w, cx);
        self.handle(cmd(Action::Toggle("a".into())), w, cx);
        assert!(assigned(self.show(), "a"));
        self.locked = false;
        let live = self.screen.current.clone();
        self.handle(cmd(Action::Toggle("a".into())), w, cx);
        assert!(!assigned(self.show(), "a"), "{}", self.status);
        assert!(
            matches!((&live, &self.screen.current), (None, None))
                || live
                    .as_ref()
                    .zip(self.screen.current.as_ref())
                    .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        );
        self.handle(Cmd::Undo(false), w, cx);
        assert!(assigned(self.show(), "a"));
        self.handle(Cmd::Undo(true), w, cx);
        assert!(!assigned(self.show(), "a"));
        self.handle(cmd(Action::Open), w, cx);
        self.handle(cmd(Action::Filter("a".into())), w, cx);
        assert!(self.finder.active);
        self.handle(cmd(Action::Delete("a".into(), true)), w, cx);
        assert!(definitions(self.project())["a"].is_object());
        self.handle(cmd(Action::Delete("a".into(), false)), w, cx);
        self.handle(cmd(Action::Delete("a".into(), true)), w, cx);
        assert!(
            definitions(self.project())["a"].is_null(),
            "{}",
            self.status
        );
        assert!(!assigned(&self.project().shows[1], "a"));
        assert!(self.catalog.tags.selected.is_empty());
        self.handle(Cmd::Undo(false), w, cx);
        assert!(assigned(&self.project().shows[1], "a"));
        self.selection = saved;
        self.undo = undo;
        self.redo = redo;
        self.locked = old_lock;
        self.drawer = old_drawer;
        self.pool = old_pool;
        self.catalog.tags = old_tags;
        self.changed(w, cx);
        self.find(w, cx);
    }
}
