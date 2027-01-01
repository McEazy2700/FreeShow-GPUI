use super::{Group, protected_intact, remove, validate};
use crate::{Cmd, Desk, Show, json, show::make_item};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use std::collections::BTreeSet;

#[test]
fn protected_items_survive_sibling_edits_and_cannot_be_removed_as_a_group() {
    let mut s = Show::new("Test", &[("Intro", "A")]);
    let id = s.cues[0].id.clone();
    let mut middle = make_item("B");
    middle["readOnly"] = json!(true);
    s.data["slides"][&id]["items"] = json!([make_item("A"), middle, make_item("C")]);
    s.compile().unwrap();
    let cue = s.cues[0].clone();
    let before = s.clone();
    assert!(remove(&mut s, &cue, &BTreeSet::from([0, 1])).is_err());
    assert!(remove(&mut s, &cue, &BTreeSet::from([0, 9])).is_err());
    assert_eq!(s.data, before.data);
    assert!(crate::shapes::order(&mut s, &cue, 1, true).is_err());
    remove(&mut s, &cue, &BTreeSet::from([0, 2])).unwrap();
    assert_eq!(s.data["slides"][&id]["items"], json!([middle]));
    protected_intact(&before, &s, &cue).unwrap();
    s.data["slides"][&id]["items"][0]["style"] = json!("left:100px");
    assert!(protected_intact(&before, &s, &cue).is_err());
}

#[test]
fn every_edit_boundary_blocks_locked_and_read_only_children() {
    let s = Show::parse(
        &json!(["test",{"name":"Test","settings":{"activeLayout":"a"},
        "layouts":{"a":{"slides":[{"id":"p","children":{"c":{}}}]}},
        "slides":{"p":{"group":"Intro","children":["c"],"items":[make_item("Parent")]},
        "c":{"items":[make_item("Child")]}}}])
        .to_string(),
    )
    .unwrap();
    let child = &s.cues[1];
    validate(&s, child).unwrap();
    for path in [
        "",
        "/layouts/a",
        "/layouts/a/slides/0",
        "/layouts/a/slides/0/children/c",
        "/slides/p",
        "/slides/c",
    ] {
        for flag in ["locked", "readOnly"] {
            let mut blocked = s.clone();
            blocked.data.pointer_mut(path).unwrap()[flag] = json!(true);
            assert!(validate(&blocked, child).is_err(), "{path} {flag}");
            assert!(crate::shapes::append(&mut blocked, child).is_err());
            assert!(remove(&mut blocked, child, &BTreeSet::from([0])).is_err());
        }
    }
}

#[test]
fn geometry_history_is_bounded_and_a_new_gesture_invalidates_redo() {
    let mut g = Group::default();
    for i in 1..=100 {
        g.checkpoint();
        g.moved.insert(0, [i as f32, 0., 20., 20.]);
    }
    for _ in 0..64 {
        assert!(g.restore(false));
    }
    assert!(!g.restore(false));
    assert_eq!(g.moved[&0][0], 36.);
    assert!(g.restore(true));
    g.checkpoint();
    g.moved.clear();
    assert!(!g.restore(true));
}

#[test]
fn nudges_preserve_spacing_and_clip_only_the_requested_axis() {
    let mut r = [(0, [4., -3., 120., 90.]), (1, [1868., 5., 50., 80.])];
    assert!(super::canvas::nudge(&mut r, 0, 10.).unwrap());
    assert_eq!(r[0].1, [6., -3., 120., 90.]);
    assert_eq!(r[1].1[0], 1870.);
    assert!(!super::canvas::nudge(&mut r, 0, 1.).unwrap());
    assert!(super::canvas::nudge(&mut r, 0, -10.).unwrap());
    assert_eq!(r[0].1[0], 0.);
    assert_eq!(r[1].1[0], 1864.);
}

impl Desk {
    pub(crate) fn canvas_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let event = |k: &str, is_held| KeyDownEvent {
            keystroke: Keystroke::parse(k).unwrap(),
            is_held,
        };
        self.handle(Cmd::Page("Edit"), w, cx);
        self.exercise_resize_history();
        self.exercise_turn_controls(w, cx);
        let cue = self.selection.cue;
        let before = self.show().data.clone();
        let depth = self.undo.len();
        let origin = self.editor.group_bounds();
        let id = self.editor.style.item;
        assert!(self.pick_item(id, false, w, cx).unwrap());
        w.focus(&self.editor.canvas_focus);
        self.shortcut_key(&event("right", false), w, cx);
        self.shortcut_key(&event("right", true), w, cx);
        self.shortcut_key(&event("ctrl-down", false), w, cx);
        let mut moved = origin;
        moved[0] += 2.;
        moved[1] += 10.;
        assert_eq!(self.editor.group_bounds(), moved, "{}", self.status);
        for k in ["ctrl-x", "ctrl-d", "ctrl-v"] {
            self.shortcut_key(&event(k, false), w, cx);
        }
        assert_eq!(self.selection.cue, cue);
        self.editor.body.update(cx, |f, cx| f.focus(w, cx));
        assert!(!self.editor.canvas_focus.is_focused(w));
        for k in ["right", "ctrl-left", "ctrl-z", "backspace", "delete"] {
            self.shortcut_key(&event(k, false), w, cx);
        }
        assert_eq!(self.editor.group_bounds(), moved);
        w.focus(&self.editor.canvas_focus);
        self.shortcut_key(&event("ctrl-z", false), w, cx);
        assert_eq!(self.editor.group_bounds()[1], origin[1]);
        self.shortcut_key(&event("ctrl-z", false), w, cx);
        assert_eq!(self.editor.group_bounds(), origin);
        self.shortcut_key(&event("ctrl-y", false), w, cx);
        assert_eq!(self.editor.group_bounds()[0], moved[0]);
        self.shortcut_key(&event("escape", false), w, cx);
        assert_eq!(self.page, "Edit");
        assert!(self.focus.is_focused(w));
        assert!(self.editor.position.hidden);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.editor.group_bounds(), origin);
        assert_eq!(self.show().data, before);
        assert_eq!(depth, self.undo.len());
        self.editor
            .body
            .update(cx, |f, cx| f.set_value("Draft", w, cx));
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(crate::value(&self.editor.body, cx), "Draft");
        assert_eq!(depth, self.undo.len());
        self.handle(Cmd::Position("discard"), w, cx);
        assert!(self.editor.position.discard_pending);
        self.shortcut_key(&event("escape", false), w, cx);
        assert!(!self.editor.position.discard_pending);
        self.handle(Cmd::Position("confirm-discard"), w, cx);
        assert_eq!(crate::value(&self.editor.body, cx), "Draft");
        self.handle(Cmd::Position("discard"), w, cx);
        self.handle(Cmd::Position("confirm-discard"), w, cx);
        assert!(!self.editor.changed(self.show(), cx));
        assert_eq!(self.undo.len(), depth);
        w.focus(&self.editor.canvas_focus);
        self.shortcut_key(&event("delete", false), w, cx);
        assert_eq!(self.undo.len(), depth + 1, "{}", self.status);
        assert!(!self.cue().layers.iter().any(|l| l.item == id));
        assert_eq!(self.selection.cue, cue);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().data, before);
        self.handle(Cmd::Page("Show"), w, cx);
    }
}

#[test]
fn upstream_onstage_and_multibox_layouts_keep_cues_and_special_fields() {
    for source in [
        include_str!("../../tests/rehearsal/outing.show"),
        include_str!("../../tests/rehearsal/response.show"),
        include_str!("../../tests/rehearsal/gather.show"),
        include_str!("../../tests/rehearsal/stories.show"),
    ] {
        let show = Show::parse(source).unwrap();
        for cue in &show.cues {
            validate(&show, cue).unwrap();
            let Some(layer) = cue.layers.first() else {
                continue;
            };
            let mut edited = show.clone();
            let mut draft = Group::default();
            let mut rect = layer.bounds;
            rect[0] += 1.;
            draft.moved.insert(layer.item, rect);
            draft
                .commit(&mut edited.data["slides"][&cue.id]["items"])
                .unwrap();
            protected_intact(&show, &edited, cue).unwrap();
            edited.compile().unwrap();
            assert_eq!(edited.cues.len(), show.cues.len());
            assert_eq!(edited.data["layouts"], show.data["layouts"]);
            assert_eq!(
                edited.cues.iter().map(|c| &c.text).collect::<Vec<_>>(),
                show.cues.iter().map(|c| &c.text).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn protected_repeats_and_legacy_children_use_their_own_occurrence() {
    let s = Show::parse(
        &json!(["test",{"name":"Test","settings":{"activeLayout":"a"},
        "layouts":{"a":{"slides":[{"id":"p"},{"id":"p","children":{"c":{"readOnly":true}}}]}},
        "slides":{"p":{"group":"Intro","children":[["c",1]],"items":[]},
        "c":{"items":[make_item("Child")]}}}])
        .to_string(),
    )
    .unwrap();
    validate(&s, &s.cues[1]).unwrap();
    assert!(validate(&s, &s.cues[3]).is_err());
    let mut edited = s.clone();
    edited.data["slides"]["c"]["items"][0]["style"] = json!("top:5px");
    assert!(protected_intact(&s, &edited, &s.cues[1]).is_err());
    let mut metadata = s.clone();
    metadata.order()[0]["disabled"] = json!(true);
    protected_intact(&s, &metadata, &s.cues[1]).unwrap();
}

#[test]
fn deselecting_last_item_never_reactivates_an_implicit_text_box() {
    let mut group = Group::default();
    group.toggle(Some(0), 0);
    assert!(group.hidden);
    group.toggle(Some(0), 1);
    assert_eq!(group.single(), Some(1));
    group.toggle(Some(0), 1);
    assert!(group.hidden);
    assert!(!group.active());
}
