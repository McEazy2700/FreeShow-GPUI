use super::*;
use edit::{Edit::*, apply};
use gpui::{KeyDownEvent, Keystroke, MouseClickEvent};

// [verse, child, child, chorus, verse, child, child, tag]. The repeats
// reference the same sources, but carry different per-occurrence options.
fn fixture() -> Show {
    let mut s = Show::new(
        "Service",
        &[
            ("Verse", "V"),
            (".", "A"),
            (".", "B"),
            ("Chorus", "C"),
            ("Tag", "T"),
        ],
    );
    let p = s.cues[0].id.clone();
    let a = s.cues[1].id.clone();
    let b = s.cues[2].id.clone();
    s.data["slides"][&p]["children"] = json!([[&a,{"future":"keep"}],&b]);
    s.data["slides"][&a]["notes"] = json!("private");
    s.data["media"]["image"] = json!({"name":"asset","path":"image.png"});
    let mut entry = json!({"id":p,"background":"image","extra":5,"children":{
        (&a):{"audio":["music"],"background":"image","custom":1},
        (&b):{"transition":{"type":"slide"}}
    }});
    let order = s.order();
    order.drain(1..3);
    order[0] = entry.clone();
    entry["nextTimer"] = json!(12);
    entry["children"][&a]["custom"] = json!(2);
    order.insert(2, entry);
    s.data["layouts"]["alternate"] = s.data["layouts"][s.layout()].clone();
    s.compile().unwrap();
    s
}
fn selected(indices: &[usize]) -> [bool; 8] {
    std::array::from_fn(|i| indices.contains(&i))
}
fn text(s: &Show) -> String {
    s.cues.iter().map(|c| c.text.as_ref()).collect()
}
fn check_other_layout(source: &Show, s: &Show) {
    let mut restored = Show::parse(&String::from_utf8(s.export().unwrap()).unwrap()).unwrap();
    assert_eq!(restored.data["media"], source.data["media"]);
    assert_eq!(
        restored.data["layouts"]["alternate"],
        source.data["layouts"]["alternate"]
    );
    restored.data["settings"]["activeLayout"] = json!("alternate");
    restored.compile().unwrap();
    assert_eq!(text(&restored), "VABCVABT");
    for c in &source.cues {
        assert_eq!(restored.data["slides"][&c.id], source.data["slides"][&c.id]);
    }
}

#[test]
fn parent_marks_include_children_and_range_skips_invisible_groups() {
    let mut s = fixture();
    s.order()[1]["disabled"] = json!(true);
    s.compile().unwrap();
    let s = Arc::new(s);
    let mut m = Marks::for_show(&s, Mode::List);
    let rows = Rows::new(&s, Mode::List, 3);
    m.pick(&s, &rows, Some(4), false).unwrap();
    assert_eq!(m.flags, selected(&[4, 5, 6]));
    m.pick(&s, &rows, Some(1), true).unwrap();
    assert_eq!(m.flags, selected(&[1, 2, 4, 5, 6]));
    m.pick(&s, &rows, Some(5), false).unwrap();
    assert_eq!(m.flags, selected(&[1, 2, 6]));
    assert_eq!(m.count, 3);
    assert!(m.pick(&s, &rows, Some(3), true).is_err());
    m.pick(&s, &rows, None, false).unwrap();
    assert_eq!(m.flags, selected(&[0, 1, 2, 4, 5, 6, 7]));
    assert!(!m.matches(&Arc::new((*s).clone()), Mode::List));
    assert!(!m.matches(&s, Mode::Groups));
}

#[test]
fn enable_disable_only_the_requested_occurrences() {
    let s = fixture();
    let flags = selected(&[0, 1, 2, 5]);
    let disabled = apply(&s, &flags, Disabled(true)).unwrap().show;
    assert_eq!(
        disabled.cues.iter().map(|c| c.disabled).collect::<Vec<_>>(),
        flags
    );
    assert_eq!(disabled.options(&disabled.cues[1]), s.options(&s.cues[1]));
    assert!(apply(&disabled, &selected(&[1]), Disabled(false)).is_err());
    let enabled = apply(&disabled, &flags, Disabled(false)).unwrap().show;
    assert!(enabled.cues.iter().all(|c| !c.disabled));
    assert_eq!(enabled.options(&enabled.cues[5])["custom"], 2);
    check_other_layout(&s, &enabled);
}

#[test]
fn duplicated_repeats_share_new_sources_but_keep_distinct_timing_and_media() {
    let s = fixture();
    let out = apply(&s, &selected(&[0, 1, 2, 4, 5, 6]), Duplicate).unwrap();
    let copy = &out.show;
    assert_eq!(text(copy), "VABCVABVABVABT");
    assert_eq!(out.remap[7], Some(13));
    assert_eq!(out.selection.iter().filter(|v| **v).count(), 6);
    for i in 0..3 {
        assert_ne!(copy.cues[7 + i].id, s.cues[i].id);
        assert_eq!(copy.cues[7 + i].id, copy.cues[10 + i].id);
    }
    let links = &copy.data["slides"][&copy.cues[7].id]["children"];
    assert_eq!(links[0][1]["future"], "keep");
    assert_eq!(links[0][0], copy.cues[8].id);
    assert_eq!(copy.cues[10].delay, 12);
    assert_eq!(copy.cues[8].notes, "private");
    assert_eq!(copy.options(&copy.cues[8]), s.options(&s.cues[1]));
    assert_eq!(copy.options(&copy.cues[11]), s.options(&s.cues[5]));
    check_other_layout(&s, copy);
}

#[test]
fn editing_children_forks_only_the_selected_occurrence() {
    let s = fixture();
    for (op, expected) in [
        (Duplicate, "VAABCVABT"),
        (Delete, "VBCVABT"),
        (Later, "VBACVABT"),
    ] {
        let out = apply(&s, &selected(&[1]), op).unwrap();
        let copy = &out.show;
        assert_eq!(text(copy), expected);
        assert_ne!(s.cues[0].id, copy.cues[0].id);
        assert_eq!(copy.cues[out.remap[4].unwrap()].id, s.cues[4].id);
        if op == Duplicate {
            assert_ne!(copy.cues[2].id, copy.cues[1].id);
            assert_eq!(copy.options(&copy.cues[2]), s.options(&s.cues[1]));
        } else if op == Delete {
            assert_eq!(out.remap[1], None);
            assert!(
                copy.options(&copy.cues[0])["children"]
                    .get(&s.cues[1].id)
                    .is_none()
            );
        } else {
            assert_eq!(out.remap[1], Some(2));
            assert_eq!(
                copy.data["slides"][&copy.cues[0].id]["children"][1][1]["future"],
                "keep"
            );
        }
        check_other_layout(&s, copy);
    }
}

#[test]
fn move_runs_stably_and_count_repeats_by_occurrence() {
    let s = fixture();
    let moved = apply(&s, &selected(&[3, 4, 5, 6]), Earlier).unwrap();
    assert_eq!(text(&moved.show), "CVABVABT");
    assert_eq!(
        moved.remap,
        [
            Some(4),
            Some(5),
            Some(6),
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(7)
        ]
    );
    assert_eq!(moved.show.cues[1].delay, 12);
    let original = apply(&moved.show, &moved.selection, Later).unwrap().show;
    assert_eq!(original.data["layouts"], s.data["layouts"]);
    let removed = apply(&s, &selected(&[0, 1, 2, 3]), Delete).unwrap();
    assert_eq!(text(&removed.show), "VABT");
    assert_eq!(removed.remap[0], None);
    assert_eq!(removed.remap[4], Some(0));
    assert_eq!(removed.show.cues[0].delay, 12);
    check_other_layout(&s, &removed.show);
}

#[test]
fn failed_bulk_edits_leave_source_intact() {
    let mut s = fixture();
    assert!(apply(&s, &[true; 8], Delete).is_err());
    assert!(apply(&s, &[true; 7], Duplicate).is_err());
    assert!(apply(&s, &selected(&[0]), Delete).is_err());
    let child = s.cues[5].id.clone();
    s.order()[2]["children"][&child]["locked"] = json!(true);
    let before = s.export().unwrap();
    for e in [Duplicate, Delete, Disabled(true), Earlier] {
        assert!(apply(&s, &selected(&[3, 4, 5, 6]), e).is_err());
    }
    assert_eq!(s.export().unwrap(), before);
}

#[test]
fn dispersed_selection_preserves_every_original_identity() {
    let s = Show::new("Show", &[("A", "a"), ("B", "b"), ("C", "c"), ("D", "d")]);
    for mask in 1..16 {
        let flags: [bool; 4] = std::array::from_fn(|i| mask & (1 << i) != 0);
        for edit in [Duplicate, Delete, Earlier, Later, Disabled(true)] {
            let Ok(out) = apply(&s, &flags, edit) else {
                assert!(matches!(edit, Earlier | Later) || edit == Delete && mask == 15);
                continue;
            };
            for (i, pos) in out.remap.iter().enumerate() {
                if let Some(n) = pos {
                    assert_eq!(s.cues[i].id, out.show.cues[*n].id);
                } else {
                    assert!(edit == Delete && flags[i]);
                }
            }
        }
    }
}

impl Desk {
    pub(crate) fn exercise_selection(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Cmd::{Bulk, Lock, Page, Select, Take, Undo, ViewMode};
        let event = |control, shift| {
            let mut click = MouseClickEvent::default();
            click.down.modifiers.control = control;
            click.down.modifiers.shift = shift;
            click.up.click_count = 1;
            ClickEvent::Mouse(click)
        };
        let key = |label: &str| KeyDownEvent {
            keystroke: Keystroke::parse(label).unwrap(),
            is_held: false,
        };
        match step {
            0 => {
                self.handle(Page("Show"), w, cx);
                if self.locked {
                    self.handle(Lock, w, cx);
                }
                self.selection.project.shows.push(Arc::new(fixture()));
                self.handle(Select(self.project().shows.len() - 1), w, cx);
                self.handle(ViewMode(Mode::Grid), w, cx);
                self.handle(Take(3), w, cx);
                self.grid_click(1, &event(true, false), w, cx);
                self.grid_click(2, &event(true, true), w, cx);
                assert_eq!(self.marks.count, 2, "{}", self.status);
                assert_eq!(self.selection.cue, 3);
                assert_eq!(self.screen.position.as_ref().unwrap().1, 3);
            }
            1 => {
                let live = self.screen.current.clone().unwrap();
                self.shortcut_key(&key("ctrl-d"), w, cx);
                assert_eq!(text(self.show()), "VABABCVABT", "{}", self.status);
                assert_eq!(self.screen.position.as_ref().unwrap().1, 5);
                assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
                self.handle(Undo(false), w, cx);
                assert!(!self.marks.active());
                assert_eq!(text(self.show()), "VABCVABT");
                self.shortcut_key(&key("ctrl-a"), w, cx);
                assert_eq!(self.marks.count, 8);
            }
            2 => {
                self.shortcut_key(&key("escape"), w, cx);
                assert!(!self.marks.active());
                assert_eq!(self.screen.position.as_ref().unwrap().1, 3);
                self.grid_click(0, &event(true, false), w, cx);
                self.shortcut_key(&key("delete"), w, cx);
                assert!(self.marks.confirm);
                assert_eq!(self.show().cues.len(), 8);
            }
            3 => {
                self.handle(Bulk(Action::Confirm), w, cx);
                assert_eq!(text(self.show()), "CVABT", "{}", self.status);
                assert_eq!(self.screen.position.as_ref().unwrap().1, 0);
                self.handle(Undo(false), w, cx);
                self.grid_click(4, &event(true, false), w, cx);
                self.handle(Bulk(Action::Disabled(true)), w, cx);
                assert!(self.show().cues[4].disabled);
                assert!(!self.show().cues[0].disabled);
            }
            _ => {
                self.handle(Bulk(Action::Disabled(false)), w, cx);
                assert!(!self.show().cues[4].disabled);
                self.grid_click(2, &event(false, true), w, cx);
                assert_eq!(self.page, "Edit");
                assert!(!self.marks.active());
                assert_eq!(self.selection.cue, 2);
                assert_eq!(self.screen.position.as_ref().unwrap().1, 3);
                self.handle(Page("Show"), w, cx);
            }
        }
    }
}
