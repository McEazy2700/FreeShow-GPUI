use super::*;
use gpui::{Keystroke, MouseButton, point, px};
use model::{Action::*, played, project_choices, slide_choices, update_metadata};

fn fixture() -> Show {
    let mut s = Show::new(
        "Presentation",
        &[("Verse", "A"), (".", "B"), ("Chorus", "C")],
    );
    let p = s.cues[0].id.clone();
    let c = s.cues[1].id.clone();
    s.data["slides"][&p]["children"] = json!([[c,{"retain":123}]]);
    s.data["slides"][&c]["notes"] = json!("Stage only");
    s.order().remove(1);
    s.order()[0]["children"][&c] = json!({"extra":"keep","background":"asset"});
    let mut repeat = s.order()[0].clone();
    repeat["children"][&c]["extra"] = json!("different");
    s.order().push(repeat);
    s.data["media"] = json!({"asset":{"id":"local.png","name":"Picture"}});
    s.data["layouts"]["other"] = s.data["layouts"][s.layout()].clone();
    s.compile().unwrap();
    s
}

#[test]
fn position_clamps_to_the_resized_window() {
    for size in [[1., 1.], [185., 165.], [1366., 850.], [2160., 1200.]] {
        for pos in [[-1., -2.], [1600., 870.], [50., 12.], [0., 0.]] {
            let [x, y, w, h] = panel::frame(pos, size, [300., 460.]);
            assert!(x >= 0. && y >= 0. && x + w <= size[0] && y + h <= size[1]);
            assert!(w > 0. && h > 0. && w <= 300. && h <= 460.);
        }
    }
    assert_eq!(
        panel::frame([120., 45.], [800., 600.], [250., 255.]),
        [120., 45., 250., 255.]
    );
}

#[test]
fn key_navigation_skips_locked_and_boundary_commands() {
    let mut p = Project::empty();
    Arc::make_mut(&mut p.shows[0]).data["locked"] = json!(true);
    let items = project_choices(&p, 0);
    for action in [Rename, Private, Played, Earlier, Later, Remove] {
        assert!(!items.find(action));
    }
    assert!(items.find(Open));
    for rev in [true, false] {
        assert_eq!(items.step(None, rev), Some(0));
        assert_eq!(items.step(Some(0), rev), Some(0));
    }
    let m = multiselect::Marks::default();
    let items = slide_choices(&p, 0, 0, &m);
    for action in [Edit, Disable, Duplicate, Remove] {
        assert!(!items.find(action));
    }
    for action in [Notes, Select, All, Copy] {
        assert!(items.find(action));
    }
    assert_eq!(items.step(Some(0), false), Some(1));
    assert_eq!(items.step(Some(1), true), Some(4));
}

#[test]
fn private_favorite_and_played_match_freeshow_document_scopes() {
    let mut p = Project::example();
    let first = p.shows[0].key.clone();
    p.interchange_data = Some(Arc::new(
        json!({"entries":{(&first):{"entry":{"id":first,"type":"show","extra":42}}}}),
    ));
    let before = p.clone();
    update_metadata(&mut p, 0, Played, "").unwrap();
    assert!(played(&p, &p.shows[0]));
    assert!(!played(&p, &p.shows[1]));
    assert!(!played(&before, &before.shows[0]));
    update_metadata(&mut p, 0, Private, "").unwrap();
    update_metadata(&mut p, 0, Favorite, "").unwrap();
    update_metadata(&mut p, 0, Rename, "  New title  ").unwrap();
    assert_eq!(p.shows[0].name(), "New title");
    assert!(organization::favorite(&p.shows[0]));
    assert_eq!(p.shows[0].data["private"], true);
    let doc: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    assert!(doc["project"]["shows"][0].get("played").is_none());
    assert_eq!(doc["project"]["shows"][0]["extra"], 42);
    assert_eq!(doc["shows"][&first]["private"], true);
    assert!(played(&p, &p.shows[0]));
    assert_ne!(before.shows[0].name(), "New title");
    assert!(update_metadata(&mut p, 0, Rename, " \n ").is_err());
    assert_eq!(p.shows[0].name(), "New title");
    p.interchange_data = Some(Arc::new(json!({"entries":false})));
    assert!(update_metadata(&mut p, 0, Played, "").is_err());
}

#[test]
fn detach_from_child_preserves_group_and_per_occurrence_options() {
    let s = fixture();
    let next = unique_group(&s, 4).unwrap();
    assert_eq!(next.cues.len(), 5);
    assert_ne!(next.cues[0].id, next.cues[3].id);
    assert_ne!(next.cues[1].id, next.cues[4].id);
    assert_eq!(next.cues[1].id, s.cues[1].id);
    assert_eq!(next.cues[4].notes, "Stage only");
    assert_eq!(next.options(&next.cues[4]), s.options(&s.cues[4]));
    assert_eq!(
        next.data["slides"][&next.cues[3].id]["children"][0][1]["retain"],
        123
    );
    assert_eq!(next.data["layouts"]["other"], s.data["layouts"]["other"]);
    assert_eq!(next.data["media"], s.data["media"]);
}

#[test]
fn child_cannot_override_disabled_parent_or_locked_sibling() {
    let mut p = Project::empty();
    let mut s = fixture();
    s.order()[0]["disabled"] = json!(true);
    s.compile().unwrap();
    p.shows[0] = Arc::new(s);
    let m = multiselect::Marks::default();
    assert!(!slide_choices(&p, 0, 1, &m).find(Enable));
    assert!(slide_choices(&p, 0, 0, &m).find(Enable));
    assert!(slide_choices(&p, 0, 4, &m).find(Unique));
    let s = Arc::make_mut(&mut p.shows[0]);
    let child = s.cues[1].id.clone();
    s.data["slides"][child]["locked"] = json!(true);
    assert!(!slide_choices(&p, 0, 0, &m).find(Enable));
    assert!(!slide_choices(&p, 0, 4, &m).find(Unique));
    assert!(unique_group(&p.shows[0], 0).is_err());
}

impl Desk {
    pub(crate) fn exercise_context(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        let click = MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(1050.), px(650.)),
            ..Default::default()
        };
        let key = |name: &str| KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
        };
        let other = self.project().shows.len().saturating_sub(2);
        match step {
            0 => {
                self.handle(Cmd::Page("Show"), w, cx);
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.selection
                    .project
                    .shows
                    .push(Arc::new(Show::new("Another", &[("Intro", "Private")])));
                self.selection.project.shows.push(Arc::new(fixture()));
                self.handle(Cmd::Select(self.project().shows.len() - 1), w, cx);
                self.handle(Cmd::ViewMode(crate::views::Mode::Grid), w, cx);
                self.handle(Cmd::Take(2), w, cx);
                self.open_context(Target::Slide(4), &click, w, cx);
                assert!(self.popup.as_ref().unwrap().choices.find(Unique));
                assert_eq!(self.selection.cue, 2);
            }
            1 => {
                self.context_key(&key("down"), w, cx);
                assert_eq!(self.popup.as_ref().unwrap().cursor, Some(0));
                self.context_key(&key("escape"), w, cx);
                assert!(self.popup.is_none());
                self.open_context(Target::Slide(4), &click, w, cx);
                self.context_action(Unique, w, cx);
                assert_ne!(
                    self.show().cues[1].id,
                    self.show().cues[4].id,
                    "{}",
                    self.status
                );
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.show().cues[1].id, self.show().cues[4].id);
                self.open_context(Target::Show(other), &click, w, cx);
            }
            2 => {
                self.context_action(Played, w, cx);
                assert!(
                    played(self.project(), &self.project().shows[other]),
                    "{}",
                    self.status
                );
                self.exercise_played_marks(other, &click, w, cx);
                self.open_context(Target::Show(other), &click, w, cx);
                self.context_action(Rename, w, cx);
                assert!(self.popup.as_ref().unwrap().rename.is_some());
            }
            3 => {
                let input = self
                    .popup
                    .as_ref()
                    .unwrap()
                    .rename
                    .as_ref()
                    .unwrap()
                    .clone();
                input.update(cx, |input, cx| input.set_value("Updated", w, cx));
                self.context_key(&key("enter"), w, cx);
                assert_eq!(
                    self.project().shows[other].name(),
                    "Updated",
                    "{}",
                    self.status
                );
                self.open_context(Target::Show(other), &click, w, cx);
                self.context_action(Remove, w, cx);
                assert!(self.popup.as_ref().unwrap().confirm);
            }
            4 => {
                self.context_action(Cancel, w, cx);
                assert_eq!(self.project().shows[other].name(), "Updated");
                self.open_context(Target::Slide(1), &click, w, cx);
                self.context_action(Select, w, cx);
                self.handle(Cmd::Bulk(multiselect::Action::Pick(4, false)), w, cx);
                self.open_context(Target::Slide(4), &click, w, cx);
                assert!(self.popup.as_ref().unwrap().choices.find(Clear));
            }
            5 => {
                self.context_action(Disable, w, cx);
                assert!(
                    self.show().cues[1].disabled && self.show().cues[4].disabled,
                    "{}",
                    self.status
                );
                assert!(!self.show().cues[0].disabled);
                self.handle(Cmd::Undo(false), w, cx);
                self.open_context(Target::Slide(0), &click, w, cx);
                self.context_action(Remove, w, cx);
                assert_eq!(self.show().cues.len(), 5);
            }
            _ => {
                let live = self.screen.current.clone().unwrap();
                self.context_action(Confirm, w, cx);
                assert_eq!(self.show().cues.len(), 3, "{}", self.status);
                assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
                self.handle(Cmd::Undo(false), w, cx);
                self.open_context(Target::Slide(1), &click, w, cx);
                self.context_action(Notes, w, cx);
                assert_eq!(self.selection.cue, 1);
                assert_eq!(self.tool, "Notes");
            }
        }
        assert_eq!(self.screen.current.as_ref().unwrap().text, "C");
        assert_eq!(self.screen.position.as_ref().unwrap().1, 2);
        assert_eq!(self.selection.show, self.project().shows.len() - 1);
    }
}

#[test]
fn played_requests_are_idempotent_and_do_not_touch_show_documents() {
    use marks::Change::{Clear, Row};
    let mut p = Project::empty();
    assert!(marks::prepare(&p, Row(0, Some(false))).unwrap().is_none());
    assert!(marks::prepare(&p, Clear).unwrap().is_none());
    assert!(marks::prepare(&p, Row(1, None)).is_err());
    assert!(p.interchange_data.is_none());

    let original = p.shows[0].clone();
    p.set_section(0, Some("Welcome")).unwrap();
    p.interchange_data = marks::prepare(&p, Row(0, Some(true))).unwrap();
    let saved = p.interchange_data.clone().unwrap();
    assert!(played(&p, &original));
    assert!(marks::prepare(&p, Row(0, Some(true))).unwrap().is_none());
    assert_eq!(p.section(0), Some("Welcome"));
    p.interchange_data = marks::prepare(&p, Row(0, None)).unwrap();
    assert!(!played(&p, &original));
    assert_eq!(saved["entries"][&original.key]["entry"]["played"], true);
    p.interchange_data = marks::prepare(&p, Row(0, None)).unwrap();
    p.interchange_data = marks::prepare(&p, Row(0, Some(false))).unwrap();
    assert!(!played(&p, &original));
    assert_eq!(p.section(0), Some("Welcome"));
    assert!(Arc::ptr_eq(&original, &p.shows[0]));
}

#[test]
fn clear_includes_hidden_references_and_keeps_repeated_show_occurrences_separate() {
    use marks::Change::{Clear, Row};
    let mut p = Project::from_data(json!({
        "project":{"id":"event","name":"Service","shows":[
            {"id":"header","type":"section","name":"Opening","played":true},
            {"id":"repeat","type":"show","played":true,"custom":{"played":true}},
            {"id":"kept","type":"other","played":true},
            {"id":"repeat","type":"show","providerItemId":"abc"},
            {"id":"outro","type":"DIVIDER","played":true}
        ]},
        "shows":{"repeat":fixture().data}
    }))
    .unwrap();
    assert_eq!(p.shows.len(), 2);
    assert!(played(&p, &p.shows[0]));
    assert!(!played(&p, &p.shows[1]));
    p.interchange_data = marks::prepare(&p, Row(1, None)).unwrap();
    assert!(p.shows.iter().all(|s| played(&p, s)));
    let before = p.clone();
    p.interchange_data = marks::prepare(&p, Clear).unwrap();
    let store = p.interchange_data.as_deref().unwrap();
    for row in &p.shows {
        assert!(!played(&p, row));
        assert!(played(&before, row));
        assert_eq!(store["entries"][&row.key]["before"][0]["played"], false);
        assert_eq!(store["entries"][&row.key]["entry"]["id"], "repeat");
    }
    assert_eq!(
        store["entries"][&p.shows[0].key]["entry"]["custom"]["played"],
        true
    );
    assert_eq!(
        store["entries"][&p.shows[1].key]["entry"]["providerItemId"],
        "abc"
    );
    assert_eq!(store["after"][0]["played"], false);
    assert!(marks::prepare(&p, Clear).unwrap().is_none());
    assert_eq!(p.section(0), Some("Opening"));
}

#[test]
fn clearing_a_mixed_project_never_partially_clears_locked_rows() {
    use marks::Change::{Clear, Row};
    let mut p = Project::example();
    let first = p.shows[0].key.clone();
    let second = p.shows[1].key.clone();
    p.interchange_data = Some(Arc::new(json!({"entries":{
        (&first):{"entry":{"played":true}},
        (&second):{"entry":{"played":false,"locked":true}}
    }})));
    let cleared = marks::prepare(&p, Clear).unwrap().unwrap();
    assert_eq!(cleared["entries"][&first]["entry"]["played"], false);
    assert_eq!(cleared["entries"][&second]["entry"]["locked"], true);
    assert!(cleared["entries"].get(&p.shows[2].key).is_none());
    assert!(marks::prepare(&p, Row(1, Some(true))).is_err());

    Arc::make_mut(p.interchange_data.as_mut().unwrap())["entries"][&second]["entry"]["played"] =
        json!(true);
    let before = p.interchange_data.clone().unwrap();
    assert!(marks::prepare(&p, Clear).is_err());
    assert!(Arc::ptr_eq(&before, p.interchange_data.as_ref().unwrap()));
    assert!(played(&p, &p.shows[0]));
    assert!(played(&p, &p.shows[1]));
    Arc::make_mut(&mut p.shows[0]).data["locked"] = json!(true);
    assert!(marks::prepare(&p, Row(0, None)).is_err());
}

#[test]
fn invalid_metadata_and_ambiguous_keys_fail_without_replacing_original_values() {
    use marks::Change::{Clear, Row};
    let mut p = Project::empty();
    let key = p.shows[0].key.clone();
    for data in [
        json!(false),
        json!({"manifest":[]}),
        json!({"manifest":{"project":{"locked":true}}}),
        json!({"manifest":{"project":{"locked":"false"}}}),
        json!({"entries":123}),
        json!({"entries":{(&key):false}}),
        json!({"entries":{(&key):{"entry":"legacy"}}}),
        json!({"entries":{(&key):{"entry":{"played":1}}}}),
        json!({"entries":{(&key):{"entry":{"locked":[]}}}}),
    ] {
        p.interchange_data = Some(Arc::new(data.clone()));
        assert!(marks::prepare(&p, Row(0, None)).is_err(), "{data}");
        assert!(marks::prepare(&p, Clear).is_err(), "{data}");
        assert!(update_metadata(&mut p, 0, Played, "").is_err());
        assert_eq!(p.interchange_data.as_deref(), Some(&data));
    }
    for data in [
        json!({"after":true}),
        json!({"after":[{"played":true,"locked":true}]}),
        json!({"manifest":{"project":{"sectionsLocked":true}},"after":[{"type":"section","played":true}]}),
        json!({"entries":{(&key):{"before":[{"played":"yes"}]}}}),
    ] {
        p.interchange_data = Some(Arc::new(data.clone()));
        assert!(marks::prepare(&p, Clear).is_err(), "{data}");
        assert_eq!(p.interchange_data.as_deref(), Some(&data));
    }
    p.interchange_data = None;
    p.shows.push(p.shows[0].clone());
    assert!(marks::prepare(&p, Row(0, None)).is_err());
    assert!(marks::prepare(&p, Clear).is_err());
}

impl Desk {
    fn exercise_played_marks(
        &mut self,
        other: usize,
        click: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.selection.show;
        let live = self.screen.current.clone().unwrap();
        let state = |d: &Self| {
            [
                played(d.project(), &d.project().shows[current]),
                played(d.project(), &d.project().shows[other]),
            ]
        };
        assert_eq!(state(self), [false, true]);
        self.handle(Cmd::Lock, w, cx);
        assert!(self.mark_active_as_played(None, w, cx).is_err());
        assert!(self.unmark_all_as_played(w, cx).is_err());
        self.handle(Cmd::Lock, w, cx);
        assert_eq!(state(self), [false, true]);

        self.open_context(Target::Show(current), click, w, cx);
        let timer = self.screen.advance;
        let pending = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        self.screen.advance = pending;
        self.mark_active_as_played(None, w, cx).unwrap();
        assert_eq!(state(self), [true, true]);
        assert!(
            self.popup
                .as_ref()
                .unwrap()
                .choices
                .0
                .iter()
                .any(|item| item.action == Played && item.text == "Mark unplayed")
        );
        self.unmark_all_as_played(w, cx).unwrap();
        assert_eq!(state(self), [false, false]);
        assert_eq!(self.screen.advance, pending);
        self.screen.advance = timer;
        self.context_action(Cancel, w, cx);
        self.unmark_all_as_played(w, cx).unwrap();
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(state(self), [true, true]);
        self.mark_active_as_played(Some(true), w, cx).unwrap();
        self.handle(Cmd::Undo(true), w, cx);
        assert_eq!(state(self), [false, false]);
        self.handle(Cmd::Undo(false), w, cx);
        self.mark_active_as_played(Some(false), w, cx).unwrap();
        assert_eq!(state(self), [false, true]);
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
    }
}
