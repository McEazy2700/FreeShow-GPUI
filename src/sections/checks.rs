use super::{model::prepare, *};
use crate::{Cmd, Selection, Show};
use gpui::{KeyDownEvent, Keystroke};

fn project() -> Project {
    let mut p = Project::empty();
    p.shows = ["A", "B", "C", "D", "E"]
        .into_iter()
        .map(|name| {
            let mut s = Show::new(name, &[("Verse", "First"), ("Chorus", "Second")]);
            s.key = name.to_string();
            Arc::new(s)
        })
        .collect();
    p.interchange_data = Some(Arc::new(json!({
        "manifest":{"project":{"name":"Order","id":"test"}},
        "entries":{
            "A":{"entry":{"id":"A","type":"show","played":true,"unknown":123},"before":[{"type":"section","name":"Opening","id":"one"}]},
            "B":{"entry":{"id":"B","type":"show","name":"Custom B"},"before":[{"type":"future","keep":true}]},
            "D":{"entry":{"id":"D","type":"show"},"before":[{"type":"section","name":"Closing","id":"two"}]},
            "E":{"entry":{"id":"E","type":"show"},"before":[{"type":"action","id":"end"}]}
        },"after":[{"type":"DIVIDER","id":"tail"}]
    })));
    p
}
fn order(p: &Project) -> String {
    p.shows.iter().map(|s| s.name()).collect()
}
fn data(p: &Project) -> &V {
    p.interchange_data.as_deref().unwrap()
}
fn metadata(p: &mut Project) -> &mut V {
    Arc::make_mut(p.interchange_data.as_mut().unwrap())
}

#[test]
fn heading_positions_and_opaque_references_survive_single_and_bulk_moves() {
    let p = project();
    let edit = prepare(&p, 2, &[0, 2], Change::Move(4)).unwrap().unwrap();
    assert_eq!(order(&edit.project), "BDEAC");
    assert_eq!(edit.selected, 4);
    assert_eq!(edit.marks, BTreeSet::from([3, 4]));
    assert_eq!(edit.project.section(0), Some("Opening"));
    assert_eq!(edit.project.section(3), Some("Closing"));
    assert_eq!(
        data(&edit.project)["entries"]["D"]["before"][0]["keep"],
        true
    );
    assert_eq!(
        data(&edit.project)["entries"]["C"]["before"][0]["id"],
        "end"
    );
    assert_eq!(data(&edit.project)["entries"]["A"]["entry"]["unknown"], 123);
    assert!(crate::context_menu::played(
        &edit.project,
        &edit.project.shows[3]
    ));
    assert_eq!(order(&p), "ABCDE");
    let moved = prepare(&p, 2, &[1, 2], Change::Step(true))
        .unwrap()
        .unwrap();
    assert_eq!(order(&moved.project), "BCADE");
    assert_eq!(moved.selected, 1);
    let back = prepare(&moved.project, 1, &[0, 1], Change::Step(false))
        .unwrap()
        .unwrap();
    assert_eq!(order(&back.project), "ABCDE");
    assert_eq!(back.project.section(0), Some("Opening"));
    assert!(prepare(&p, 2, &[2], Change::Move(2)).unwrap().is_none());
    assert!(prepare(&p, 0, &[0], Change::Step(true)).unwrap().is_none());
    assert!(prepare(&p, 0, &[0], Change::Move(6)).is_err());
}

#[test]
fn removing_a_run_preserves_hidden_items_in_export_order() {
    let p = project();
    let edit = prepare(&p, 1, &[0, 1, 4], Change::Remove).unwrap().unwrap();
    assert_eq!(order(&edit.project), "CD");
    assert_eq!(edit.selected, 0);
    assert_eq!(edit.project.section(0), Some("Opening"));
    assert_eq!(edit.project.section(1), Some("Closing"));
    let manifest: V = serde_json::from_slice(&edit.project.interchange().unwrap()).unwrap();
    let rows = manifest["project"]["shows"].as_array().unwrap();
    let kinds: Vec<_> = rows.iter().map(|row| string(&row["type"])).collect();
    assert_eq!(
        kinds,
        [
            "section", "future", "show", "section", "show", "action", "DIVIDER"
        ]
    );
    assert_eq!(rows[1]["keep"], true);
    assert_eq!(rows[5]["id"], "end");
    assert!(prepare(&p, 0, &[0, 1, 2, 3, 4], Change::Remove).is_err());
    assert!(prepare(&p, 0, &[2, 2], Change::Remove).is_err());
    assert!(prepare(&p, 0, &[6], Change::Remove).is_err());
}

#[test]
fn duplicates_keep_layout_identity_without_played_state_or_headings() {
    let mut p = project();
    let layout = p.shows[0].layout().to_string();
    metadata(&mut p)["entries"]["A"]["entry"]["layout"] = json!(layout);
    let edit = prepare(&p, 3, &[0], Change::Duplicate).unwrap().unwrap();
    assert_eq!(order(&edit.project), "AABCDE");
    assert_eq!(edit.selected, 4);
    let copy = &edit.project.shows[1];
    assert_ne!(copy.key, "A");
    let slot = &data(&edit.project)["entries"][&copy.key];
    assert_eq!(slot["entry"]["id"], "A");
    assert_eq!(slot["entry"]["layout"], layout);
    assert!(slot["entry"]["played"].is_null() && slot["before"].is_null());
    assert_eq!(slot["entry"]["unknown"], 123);
    assert_eq!(edit.project.section(0), Some("Opening"));
    assert_eq!(edit.project.section(1), None);
    assert_eq!(p.shows.len(), 5);
}

#[test]
fn locks_and_corruption_block_all_mutation_paths() {
    for reason in 0..6 {
        let mut p = project();
        match reason {
            0 => metadata(&mut p)["manifest"]["project"]["locked"] = json!(true),
            1 => metadata(&mut p)["entries"]["A"]["entry"]["locked"] = json!(true),
            2 => Arc::make_mut(&mut p.shows[0]).data["locked"] = json!(true),
            3 => metadata(&mut p)["entries"]["A"]["entry"]["locked"] = json!("false"),
            4 => metadata(&mut p)["entries"]["B"]["before"] = json!(false),
            _ => p.shows[4] = p.shows[2].clone(),
        }
        for op in [
            Change::Move(1),
            Change::Step(false),
            Change::Duplicate,
            Change::Remove,
        ] {
            assert!(prepare(&p, 0, &[0], op).is_err(), "{reason} {op:?}");
        }
    }
    let mut p = project();
    metadata(&mut p)["entries"]["B"]["entry"]["locked"] = json!(true);
    assert!(prepare(&p, 0, &[0], Change::Move(4)).is_err());
    assert!(prepare(&p, 0, &[0], Change::Step(false)).is_err());
    let mut p = project();
    metadata(&mut p)["manifest"]["project"]["sectionsLocked"] = json!(true);
    assert!(prepare(&p, 0, &[1], Change::Move(3)).is_err());
    assert!(prepare(&p, 0, &[3, 4], Change::Remove).is_err());
    assert!(prepare(&p, 0, &[1], Change::Move(2)).is_ok());
    assert!(p.set_section(3, Some("Edited")).is_err());
    let mut p = project();
    metadata(&mut p)["entries"]["B"]["before"][0]["locked"] = json!(true);
    assert!(prepare(&p, 0, &[0], Change::Step(false)).is_err());
}

impl Desk {
    pub(crate) fn exercise_project_rows(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let p = project();
        let list = List::new(&p, w, cx);
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.page,
            std::mem::take(&mut self.undo),
            std::mem::take(&mut self.redo),
            std::mem::replace(&mut self.order, list),
            self.advance_on_end,
        );
        self.page = "Show";
        self.selection = Selection {
            project: p,
            show: 0,
            cue: 0,
        };
        self.screen = Default::default();
        self.changed(w, cx);
        self.handle(Cmd::Fold(0), w, cx);
        self.handle(Cmd::Fold(3), w, cx);
        assert_eq!(self.order.rows.len(), 2);
        self.handle(Cmd::Locate(1, 1), w, cx);
        assert_eq!(self.order.rows.len(), 5);
        assert_eq!(self.selection.cue, 1);
        self.handle(Cmd::Fold(3), w, cx);
        let first = self.project().shows[1].clone();
        self.screen.take(&first, 1);
        let live = self.screen.current.clone().unwrap();
        let token = |d: &Desk, i: usize| d.order.token(i, &d.project().shows[i]);
        let stale = Cmd::ProjectRows(Action::Drop(token(self, 0), token(self, 4)));
        let pick = |d: &Desk, i, extend| Cmd::ProjectRows(Action::Pick(token(d, i), extend));
        self.handle(pick(self, 1, false), w, cx);
        self.handle(pick(self, 2, true), w, cx);
        assert_eq!(self.order.marks.len(), 2);
        self.handle(stale.clone(), w, cx);
        assert_eq!(self.undo.len(), 0);
        self.project_key(
            &KeyDownEvent {
                keystroke: Keystroke::parse("up").unwrap(),
                is_held: false,
            },
            w,
            cx,
        );
        assert_eq!(order(self.project()), "BCADE", "{}", self.status);
        assert_eq!(self.selection.cue, 1);
        assert_eq!(self.selection.show, 0);
        self.handle(Cmd::Remove, w, cx);
        assert!(self.order.confirm);
        assert_eq!(self.undo.len(), 1);
        self.handle(Cmd::ProjectRows(Action::Confirm), w, cx);
        assert_eq!(order(self.project()), "ADE", "{}", self.status);
        assert!(self.screen.position.is_none());
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        self.handle(Cmd::Undo(false), w, cx);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(order(self.project()), "ABCDE");
        self.handle(stale, w, cx);
        assert_eq!(self.undo.len(), 0);
        self.handle(
            Cmd::ProjectRows(Action::Drop(token(self, 0), token(self, 3))),
            w,
            cx,
        );
        assert_eq!(order(self.project()), "BCDAE", "{}", self.status);
        assert_eq!(self.selection.show, 3);
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        (
            self.selection,
            self.screen,
            self.page,
            self.undo,
            self.redo,
            self.order,
            self.advance_on_end,
        ) = saved;
        self.reset_editor(w, cx);
        self.reveal();
        self.writer.enqueue(self.project());
        self.sync(cx);
    }
}
