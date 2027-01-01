use super::{Cmd, Context, Desk, Operation, Project, Window, json, prepare, song};
use crate::{
    V,
    api::{
        command::{self, Command},
        snapshot::library,
    },
};
use freeshow_controls::Action;
use std::sync::Arc;

fn delay(seconds: u64) -> Operation {
    Operation::Advance {
        seconds,
        expected_layout: None,
    }
}
fn layout_request(value: u64) -> V {
    json!({"action":"set_next_slide_timer","value":value})
}

#[test]
fn upstream_default_is_layout_wide_and_one_shot_is_explicit() {
    let p = Project::empty();
    let request = |v| command::parse(&v, &p, 0);
    let layout = layout_request(30);
    let Command::Arrangement(edit) = request(layout.clone()).unwrap() else {
        panic!("expected an arrangement edit")
    };
    assert_eq!(edit.show, "active");
    assert_eq!(edit.op, delay(30));
    for value in [0, 1, 86400] {
        let live = json!({"action":"set_next_slide_timer","scope":"live","value":value});
        assert_eq!(
            request(live).unwrap(),
            Command::Control(Action::Countdown(value))
        );
    }
    for value in [
        json!(-1),
        json!(86401),
        json!(0.5),
        json!("4"),
        json!(true),
        V::Null,
    ] {
        for scope in ["live", "layout"] {
            assert!(
                request(json!({"action":"set_next_slide_timer","scope":scope,"value":value}))
                    .is_err()
            );
        }
    }
    for bad in [
        json!({"action":"set_next_slide_timer"}),
        json!({"action":"set_next_slide_timer","scope":null,"value":8}),
        json!({"action":"set_next_slide_timer","scope":"all","value":8}),
        json!({"action":"set_next_slide_timer","scope":"live","value":8,"showId":"active"}),
        json!({"action":"set_next_slide_timer","value":8,"layoutID":"misspelt"}),
        json!({"action":"set_next_slide_timer","value":8,"index":1}),
        json!({"action":"set_next_slide_timer","value":8,"layoutId":""}),
    ] {
        assert!(request(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn repeated_children_are_separate_preserve_unknown_fields_and_compile_identically() {
    let mut old = song();
    let child = old.cues[1].id.clone();
    old.order()[0]["children"][&child]["end"] = json!(true);
    old.order()[0]["children"][&child]["nextTimer"] = json!(17);
    old.order()[1]["disabled"] = json!(true);
    old.compile().unwrap();
    let changed = prepare(&old, &delay(9)).unwrap().unwrap();
    assert!(changed.cues[2].disabled);
    assert!(
        changed
            .cues
            .iter()
            .all(|c| c.delay == 9 && changed.options(c)["nextTimer"] == 9)
    );
    assert_eq!(changed.options(&changed.cues[1])["notes"], "keep");
    assert_eq!(changed.options(&changed.cues[4])["extra"], 42);
    assert_eq!(
        changed.options(&changed.cues[3])["actions"]["test"],
        "preserve"
    );
    assert!(changed.options(&changed.cues[1])["end"].is_null());
    assert_eq!(changed.options(&changed.cues[4])["end"], true);
    assert_eq!(old.cues[1].delay, 17);
    assert_eq!(old.cues[4].delay, 0);
    assert!(Arc::ptr_eq(&old.cues[4].layers, &changed.cues[4].layers));
    assert_eq!(old.data["slides"], changed.data["slides"]);
    assert_eq!(
        old.data["layouts"]["alternate"],
        changed.data["layouts"]["alternate"]
    );
    let mut loaded: crate::Show =
        serde_json::from_slice(&serde_json::to_vec(&changed).unwrap()).unwrap();
    loaded.compile().unwrap();
    for (n, c) in loaded.cues.iter().enumerate() {
        assert_eq!(c.delay, changed.cues[n].delay);
        assert_eq!(loaded.options(c), changed.options(&changed.cues[n]));
    }
    assert!(prepare(&loaded, &delay(9)).unwrap().is_none());
    let off = prepare(&loaded, &delay(0)).unwrap().unwrap();
    assert!(
        off.cues
            .iter()
            .all(|c| c.delay == 0 && off.options(c)["end"] != true)
    );
    assert!(prepare(&off, &delay(0)).unwrap().is_none());
}
#[test]
fn several_manual_loops_survive_and_disabled_tail_uses_the_final_occurrence() {
    let mut s = song();
    s.order()[0]["end"] = json!(true);
    s.order()[1]["end"] = json!(true);
    s.order()[2]["disabled"] = json!(true);
    s.order()[2].as_object_mut().unwrap().remove("children");
    s.compile().unwrap();
    let changed = prepare(&s, &delay(3)).unwrap().unwrap();
    let loops = |s: &crate::Show| {
        s.cues
            .iter()
            .enumerate()
            .filter_map(|(n, c)| (s.options(c)["end"] == true).then_some(n))
            .collect::<Vec<_>>()
    };
    assert_eq!(loops(&changed), vec![0, 2, 4]);
    assert_eq!(changed.cues[4].delay, 3);
    assert!(changed.cues[4].disabled);
    assert!(prepare(&changed, &delay(3)).unwrap().is_none());
    let off = prepare(&changed, &delay(0)).unwrap().unwrap();
    assert_eq!(loops(&off), vec![0, 2]);
    assert!(prepare(&off, &delay(0)).unwrap().is_none());
    s.order()[1].as_object_mut().unwrap().remove("end");
    assert!(prepare(&s, &delay(0)).unwrap().is_none());
}
#[test]
fn refuse_stale_malformed_or_protected_occurrences_before_editing_any_row() {
    for case in 0..10 {
        let mut s = song();
        let child = s.cues[4].id.clone();
        let root = s.cues[3].id.clone();
        match case {
            0 => s.order()[2]["locked"] = json!(true),
            1 => s.order()[2]["children"][&child]["locked"] = json!(true),
            2 => s.data["slides"][&child]["items"][0]["locked"] = json!(true),
            3 => s.data["slides"][&root]["children"][0][1]["locked"] = json!(true),
            4 => s.order()[2]["children"][&child]["end"] = json!("custom"),
            5 => s.order()[2]["nextTimer"] = json!(0.5),
            6 => s.data["settings"]["locked"] = json!(true),
            7 => s.cues.swap(3, 4),
            8 => {
                s.cues.pop();
            }
            _ => s.order()[2]["disabled"] = json!(true),
        }
        let data = s.data.clone();
        assert!(prepare(&s, &delay(7)).is_err(), "case {case}");
        assert_eq!(data, s.data);
    }
    let s = song();
    assert!(
        prepare(
            &s,
            &Operation::Advance {
                seconds: 5,
                expected_layout: Some("alternate".into())
            }
        )
        .is_err()
    );
}
#[test]
fn feedback_contains_timing_but_never_raw_actions_or_private_fields() {
    let mut p = Project::empty();
    p.shows = vec![Arc::new(prepare(&song(), &delay(11)).unwrap().unwrap())];
    let request = json!({"id":"active"});
    let layout = library("get_show_layout", &request, &p, 0).unwrap();
    let show = library("get_show", &request, &p, 0).unwrap();
    for value in [&layout, &show] {
        assert!(!value.to_string().contains("preserve"));
        assert!(!value.to_string().contains("keep"));
    }
    assert_eq!(
        layout[4]["data"],
        json!({"disabled":false,"end":true,"nextTimer":11})
    );
    assert_eq!(layout[1]["data"]["end"], false);
    let layout_id = p.shows[0].layout();
    let child = &p.shows[0].cues[4].id;
    assert_eq!(
        show["layouts"][layout_id]["slides"][2]["children"][child],
        layout[4]["data"]
    );
}
impl Desk {
    pub(super) fn check_layout_advance(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let baseline = self.project().shows[self.selection.show].clone();
        let live = self.screen.current.clone().unwrap();
        let undo = self.undo.len();
        let request = layout_request(19);
        let clear = json!({"action":"clear_next_timer"});
        let command = json!({"action":"set_next_slide_timer","scope":"live","value":20});
        let wrong =
            json!({"action":"set_next_slide_timer","value":9,"showId":self.project().shows[1].key});
        assert!(self.api_request(&wrong, w, cx).is_err());
        let stale = json!({"action":"set_next_slide_timer","value":9,"layoutId":"main-missing"});
        assert!(self.api_request(&stale, w, cx).is_err());
        self.locked = true;
        assert!(self.api_request(&request, w, cx).is_err());
        assert!(self.api_request(&command, w, cx).is_err());
        self.locked = false;
        self.editor.styled = true;
        assert!(self.api_request(&request, w, cx).is_err());
        self.editor.styled = false;
        self.api_request(&command, w, cx).unwrap();
        assert!(self.screen.advance.is_some());
        assert!(self.api_request(&request, w, cx).is_err());
        self.api_request(&clear, w, cx).unwrap();
        assert!(self.screen.advance.is_none());
        assert_eq!(self.undo.len(), undo);
        assert!(Arc::ptr_eq(
            &baseline,
            &self.project().shows[self.selection.show]
        ));
        for _ in 0..2 {
            self.api_request(&request, w, cx).unwrap();
        }
        assert!(self.screen.advance.is_none());
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        assert_eq!(self.undo.len(), undo + 1);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().data, baseline.data);
        self.handle(Cmd::Undo(true), w, cx);
        assert!(self.show().cues.iter().all(|c| c.delay == 19));
        self.api_request(&json!({"action":"last_slide"}), w, cx)
            .unwrap();
        assert_eq!(self.selection.cue, 4);
        assert!(self.screen.advance.is_some());
        self.api_request(&json!({"action":"next_slide"}), w, cx)
            .unwrap();
        assert_eq!(self.selection.cue, 0);
        assert!(self.screen.advance.is_some());
        self.api_request(&clear, w, cx).unwrap();
        self.api_request(&layout_request(0), w, cx).unwrap();
        assert_eq!(self.undo.len(), undo + 2);
        assert!(self.screen.advance.is_none());
        assert!(self.show().cues.iter().all(|c| c.delay == 0));
    }
}
