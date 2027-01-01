use super::{
    Button, Edit, Revision, edit,
    model::{self, Arg, Op, Plan, Run, TYPES, Target, immediate, rows},
};
use crate::{Cmd, Desk, Project, Show, V, action_history::Source, json};
use freeshow_controls::Action as A;
use gpui::{Context, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn sample(table: V) -> Project {
    let mut p = Project::empty();
    p.shows[0] = Arc::new(Show::new("Demo", &[("Intro", "One"), ("Verse", "Two")]));
    p.interchange_data = Some(Arc::new(
        json!({"manifest":{"project":{"id":"service"},"actions":table,"custom":{"keep":true}}}),
    ));
    p
}
fn target() -> Target {
    Target::Button("a".into())
}
fn index(key: &str) -> usize {
    TYPES.iter().position(|t| t.0 == key).unwrap()
}
fn timed() -> Project {
    sample(
        json!({"a":{"name":"Blackout","triggers":["wait","clear_slide","wait:1","clear_background"],"actionValues":{"wait":{"number":0.5},"wait:1":{"number":2}}}}),
    )
}
#[test]
fn waits_are_relative_to_each_executed_step_and_never_busy_loop() {
    let now = Instant::now();
    let mut run = Run::new(
        Arc::new(Plan::compile(&timed(), target()).unwrap()),
        now,
        Source::Sequence,
    );
    assert_eq!(run.advance(now), Some(Op::Wait(Duration::from_millis(500))));
    assert_eq!(run.advance(now + Duration::from_millis(499)), None);
    let late = now + Duration::from_secs(4);
    assert_eq!(run.advance(late), Some(Op::Control(A::ClearSlide)));
    assert_eq!(run.advance(late), Some(Op::Wait(Duration::from_secs(2))));
    assert_eq!(run.advance(late), None);
    let end = late + Duration::from_secs(2);
    assert_eq!(run.advance(end), Some(Op::Control(A::ClearBackground)));
    assert!(run.complete(end));
}
#[test]
fn nested_actions_expand_in_order_and_cycles_are_rejected() {
    let mut p = sample(
        json!({"a":{"name":"Top","triggers":["next_slide","run_action","previous_slide"],"actionValues":{"run_action":{"id":"b"}}},"b":{"name":"Nested","triggers":["clear_audio"]}}),
    );
    let plan = Plan::compile(&p, target()).unwrap();
    assert_eq!(plan.steps.len(), 3);
    assert_eq!(plan.steps[1].op, Op::Control(A::ClearAudio));
    Arc::make_mut(p.interchange_data.as_mut().unwrap())["manifest"]["actions"]["b"] =
        json!({"triggers":["run_action"],"actionValues":{"run_action":{"id":"a"}}});
    assert!(Plan::compile(&p, target()).is_err());
}
#[test]
fn untrusted_chains_are_rejected_as_a_whole() {
    for row in [
        json!({"name":"A","triggers":["clear_audio","send_rest_command"]}),
        json!({"name":"A","triggers":["play_media"]}),
        json!({"name":"A","triggers":["start_camera"]}),
        json!({"name":"A","triggers":["send_midi"]}),
        json!({"name":"A","triggers":["lock_output"]}),
        json!({"name":"A","triggers":["start_output_recording"]}),
        json!({"name":"A","triggers":["clear_audio"],"conditions":{"clear_audio":{"value":false}}}),
        json!({"name":"A","triggers":["wait"],"actionValues":{"wait":{"number":-1}}}),
        json!({"name":"A","triggers":["wait"],"actionValues":{"wait":{"number":1e18}}}),
        json!({"name":"A","triggers":["run_action"],"actionValues":{"run_action":{"id":"missing"}}}),
        json!({"name":"A","triggers":vec!["next_slide";129]}),
        json!({"name":"A","triggers":["clear_slide"],"enabled":false}),
        json!({"name":"A","triggers":["clear_slide"],"enabled":"false"}),
    ] {
        let p = sample(json!({"a":row}));
        assert!(Plan::compile(&p, target()).is_err(), "{row}");
    }
    assert!(!immediate(&json!({"triggers":["wait","clear_audio"]})));
    assert!(!immediate(&json!({"triggers":vec!["clear_audio";129]})));
    assert!(!immediate(
        &json!({"triggers":["clear_audio"],"enabled":"false"})
    ));
    assert!(immediate(
        &json!({"triggers":["clear_audio","clear_background:2"]})
    ));
}
#[test]
fn repeated_trigger_edits_preserve_independent_values_and_opaque_project_fields() {
    let p = sample(json!({}));
    let (p, key) = edit::apply(&p, (0, 0), "", Edit::Create, "Demo", "").unwrap();
    let change = |p: &Project, edit, value: &str| {
        edit::apply(p, (0, 0), &key, edit, "Demo", value).unwrap().0
    };
    let p = change(&p, Edit::Add(index("wait")), "3");
    let p = change(&p, Edit::Duplicate(0), "");
    let p = change(&p, Edit::Update(1), "0.25");
    let p = change(&p, Edit::Shift(1, -1), "");
    let plan = Plan::compile(&p, Target::Button(key.clone())).unwrap();
    assert_eq!(plan.steps[0].op, Op::Wait(Duration::from_millis(250)));
    assert_eq!(plan.steps[1].op, Op::Wait(Duration::from_secs(3)));
    let p = change(&p, Edit::Remove(0), "");
    let doc: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    assert_eq!(
        doc["actions"][&key]["actionValues"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(doc["custom"]["keep"], true);
}
#[test]
fn new_project_keeps_named_actions_and_links_across_export_import() {
    let (p, key) = edit::apply(&Project::empty(), (0, 0), "", Edit::Create, "Pause", "").unwrap();
    let (p, _) = edit::apply(&p, (0, 0), &key, Edit::Add(index("wait")), "", "4").unwrap();
    let (p, _) = edit::apply(&p, (0, 0), &key, Edit::Attach(true), "", "").unwrap();
    let doc: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    let imported = Project::from_data(doc).unwrap();
    let named = Plan::compile(&imported, Target::Button(key)).unwrap();
    assert_eq!(named.name, "Pause");
    let linked = Plan::compile(&imported, Target::Slide(0, 0)).unwrap();
    assert_eq!(linked.steps[0].op, Op::Wait(Duration::from_secs(4)));
}
#[test]
fn occurrence_links_roundtrip_and_arming_is_invalidated_by_show_or_project_replacement() {
    let mut p = timed();
    let s = Arc::make_mut(&mut p.shows[0]);
    let row = s.order()[0].clone();
    s.order().push(row);
    s.compile().unwrap();
    let (p, _) = edit::apply(&p, (0, 2), "a", Edit::Attach(true), "", "").unwrap();
    let show = &p.shows[0];
    assert!(rows(show, &show.cues[0]).is_null());
    assert!(model::linked(&rows(show, &show.cues[2])[0], "a"));
    assert_eq!(
        Plan::compile(&p, Target::Slide(0, 2)).unwrap().steps.len(),
        4
    );
    assert!(Plan::compile(&p, Target::Slide(0, 0)).is_err());
    let revision = Revision::new(&p);
    let clone = p.clone();
    assert!(revision.matches(&clone));
    let mut replaced = p.clone();
    replaced.shows[0] = Arc::new((**show).clone());
    assert!(!revision.matches(&replaced));
    let (edited, _) = edit::apply(&p, (0, 2), "a", Edit::Rename, "New", "").unwrap();
    assert!(!revision.matches(&edited));
    let (detached, _) = edit::apply(&p, (0, 2), "a", Edit::Attach(false), "", "").unwrap();
    assert!(Plan::compile(&detached, Target::Slide(0, 2)).is_err());
}
#[test]
fn indices_are_one_based_in_the_editor_and_zero_based_in_show_files() {
    let spec = &TYPES[index("index_select_slide")];
    assert_eq!(spec.2, Arg::Index);
    assert_eq!(model::args(spec, "2").unwrap()["index"], 1);
    for invalid in ["", "0", "-1", "NaN", "1.25", "999999"] {
        assert!(model::args(spec, invalid).is_err())
    }
    let (p, _) = edit::apply(&timed(), (0, 1), "a", Edit::Current, "", "").unwrap();
    let op = Plan::compile(&p, target())
        .unwrap()
        .steps
        .last()
        .unwrap()
        .op
        .clone();
    assert!(matches!(
        op.command(&p, 0).unwrap(),
        A::Cue { index: 1, .. }
    ));
    assert!(op.command(&timed(), 0).is_err());
}

impl Desk {
    pub(crate) fn macros_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = self.selection.clone();
        let old_log = std::mem::take(&mut self.macros.history);
        let before = self.screen.clone();
        let (project, _) = edit::apply(&timed(), (0, 0), "a", Edit::Attach(true), "", "").unwrap();
        self.selection.project = project;
        self.selection.show = 0;
        self.selection.cue = 0;
        self.handle(Cmd::Page("Actions"), w, cx);
        self.handle(Cmd::Take(0), w, cx);
        assert!(self.macros.running.is_none());
        let arm = |d: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            d.macro_button(Button::Review(Target::Slide(0, 0)), w, cx)
                .unwrap();
            d.macro_button(Button::Arm, w, cx).unwrap();
            d.handle(Cmd::Take(0), w, cx);
            assert!(d.macros.running.is_some());
        };
        arm(self, w, cx);
        let serial = self.macros.serial;
        let now = Instant::now();
        self.macro_tick(serial, now, w, cx);
        assert!(!self.screen.hide_text);
        self.handle(Cmd::Lock, w, cx);
        assert!(
            self.macro_tick(serial, now + Duration::from_secs(3), w, cx)
                .is_none()
        );
        assert!(!self.screen.hide_text && self.macros.armed.is_empty());
        self.handle(Cmd::Lock, w, cx);
        arm(self, w, cx);
        let serial = self.macros.serial;
        let now = Instant::now();
        self.macro_tick(serial, now, w, cx);
        self.macro_tick(serial, now + Duration::from_secs(1), w, cx);
        assert!(self.screen.hide_text);
        assert_eq!(
            self.macros.history.last(),
            Some((Source::SlideSequence, "clear_slide", 1))
        );
        self.macro_button(Button::Stop, w, cx).unwrap();
        assert!(
            self.macro_tick(serial, now + Duration::from_secs(9), w, cx)
                .is_none()
        );
        assert!(!self.screen.hide_bg);
        self.selection.project = edit::apply(
            &timed(),
            (0, 0),
            "a",
            Edit::Bind(0, "release", true),
            "",
            "",
        )
        .unwrap()
        .0;
        self.handle(Cmd::Take(0), w, cx);
        self.screen.change = None;
        let b = self.cue().layers[0].button.clone().unwrap();
        self.macro_button(Button::Review(target()), w, cx).unwrap();
        self.macro_button(Button::Arm, w, cx).unwrap();
        self.trigger_item(&b, "a", cx);
        assert!(self.macros.running.is_none());
        self.macro_button(Button::Review(target()), w, cx).unwrap();
        self.macro_button(Button::ArmOutput, w, cx).unwrap();
        self.screen.hide_text = true;
        self.trigger_item(&b, "a", cx);
        assert!(self.macros.running.is_none());
        self.screen.hide_text = false;
        self.trigger_item(&b, "a", cx);
        assert!(self.macros.running.is_some());
        self.macro_button(Button::Stop, w, cx).unwrap();
        assert!(self.macros.output_buttons.is_empty());
        self.handle(Cmd::Page("Action history"), w, cx);
        self.clear_action_history(cx);
        assert!(!self.action_history_tick());
        let command = json!({"action":"clear_next_timer"});
        self.handle(Cmd::Lock, w, cx);
        assert!(self.api_request(&command, w, cx).is_err());
        assert!(self.macros.history.last().is_none());
        self.handle(Cmd::Lock, w, cx);
        self.api_request(&command, w, cx).unwrap();
        self.api_request(&command, w, cx).unwrap();
        assert_eq!(
            self.macros.history.last(),
            Some((Source::Api, "clear_next_timer", 2))
        );
        assert!(self.action_history_tick());
        let _ = self.action_history_panel(gpui::div(), cx);
        self.clear_action_history(cx);
        assert!(self.macros.history.last().is_none());
        self.macros.history = old_log;
        self.selection = saved;
        self.screen = before;
        self.handle(Cmd::Page("Show"), w, cx);
    }
}

#[test]
fn pointer_assignments_are_private_cow_and_preserve_foreign_edges() {
    let mut p = timed();
    let show = Arc::make_mut(&mut p.shows[0]);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["items"][0]["button"] = json!({"press":"external","other":42});
    show.compile().unwrap();
    let bind = |p: &Project, edge, add| {
        edit::apply(p, (0, 0), "a", Edit::Bind(0, edge, add), "", "").map(|v| v.0)
    };
    assert!(bind(&p, "press", true).is_err());
    assert!(bind(&p, "press", false).is_err());
    let bound = bind(&p, "release", true).unwrap();
    let read = |p: &Project| p.shows[0].data["slides"][&id]["items"][0]["button"].clone();
    assert!(read(&p)["release"].is_null());
    assert_eq!(
        read(&bound),
        json!({"press":"external","release":"a","other":42})
    );
    assert_eq!(read(&bind(&bound, "release", false).unwrap()), read(&p));
    Arc::make_mut(&mut p.shows[0]).data["slides"][&id]["items"][0]["locked"] = json!(true);
    assert!(bind(&p, "release", true).is_err());
}

impl Desk {
    /// Exercise authenticated dispatch, native operator buttons, live effects
    /// and cancellation in a single update, before queued GPUI ticks can run.
    pub(crate) fn exercise_macro_api(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = self.selection.clone();
        let screen = self.screen.clone();
        self.selection.project = timed();
        self.selection.show = 0;
        self.selection.cue = 0;
        self.handle(Cmd::Page("Actions"), w, cx);
        self.handle(Cmd::Take(0), w, cx);
        self.macro_test_api(true, w, cx);
        let apply = |d: &mut Self, v: &V, w: &mut Window, cx: &mut Context<Self>| {
            d.macro_test_request(v, Instant::now(), w, cx)
        };
        let review = |d: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            d.macro_button(Button::Review(target()), w, cx).unwrap()
        };
        let list = json!({"action":"get_actions"});
        let run = json!({"action":"run_action","id":"a"});
        let by_name = json!({"action":"name_run_action","value":"Blackout"});
        let toggle = json!({"action":"toggle_action","id":"a"});
        let off = json!({"action":"toggle_action","id":"a","value":false});
        let stale = Instant::now() - Duration::from_secs(1);
        assert!(apply(self, &run, w, cx).is_err());
        assert!(apply(self, &toggle, w, cx).is_err());
        assert!(self.macro_button(Button::AllowApi, w, cx).is_err());
        review(self, w, cx);
        self.macro_button(Button::ArmOutput, w, cx).unwrap();
        assert!(apply(self, &by_name, w, cx).is_err());
        review(self, w, cx);
        self.macro_button(Button::AllowApi, w, cx).unwrap();
        let row = apply(self, &list, w, cx).unwrap().unwrap()["data"][0].clone();
        assert_eq!(row["canRun"], true, "{row}");
        assert_eq!(row["apiApproved"], true);
        assert!(row.get("triggers").is_none());
        assert!(self.api_request(&run, w, cx).is_err());
        assert!(self.macro_test_request(&run, stale, w, cx).is_err());
        apply(self, &off, w, cx).unwrap();
        apply(self, &off, w, cx).unwrap();
        assert!(apply(self, &run, w, cx).is_err());
        apply(self, &toggle, w, cx).unwrap();
        assert!(self.macros.output_buttons.contains("a"));
        apply(self, &by_name, w, cx).unwrap();
        // Monitoring a reviewed action must not cancel its pending steps.
        self.handle(Cmd::Page("Action history"), w, cx);
        assert_eq!(
            self.macros.history.last(),
            Some((Source::Api, "name_run_action", 1))
        );
        assert_eq!(
            apply(self, &list, w, cx).unwrap().unwrap()["data"][0]["apiRunning"],
            true
        );
        let serial = self.macros.serial;
        let now = Instant::now();
        self.macro_tick(serial, now, w, cx);
        assert!(!self.screen.hide_text);
        self.macro_tick(serial, now + Duration::from_secs(1), w, cx);
        assert!(self.screen.hide_text);
        assert_eq!(
            self.macros.history.last(),
            Some((Source::ApiSequence, "clear_slide", 1))
        );
        self.clear_action_history(cx);
        assert!(self.macros.running.is_some());
        self.handle(Cmd::Page("Actions"), w, cx);
        apply(self, &off, w, cx).unwrap();
        assert!(self.macros.running.is_none());
        self.macro_tick(serial, now + Duration::from_secs(5), w, cx);
        assert!(!self.screen.hide_bg);
        // A controller toggle cannot stop an operator's manual run.
        self.macro_button(Button::Quick(target()), w, cx).unwrap();
        apply(self, &off, w, cx).unwrap();
        assert!(self.macros.running.is_some());
        self.macro_button(Button::RevokeApi("a".into()), w, cx)
            .unwrap();
        assert!(self.macros.running.is_some() && self.macros.armed.contains_key(&target()));
        assert!(apply(self, &toggle, w, cx).is_err());
        self.macro_button(Button::Stop, w, cx).unwrap();
        review(self, w, cx);
        self.macro_button(Button::AllowApi, w, cx).unwrap();
        assert!(self.macros.armed.is_empty() && self.macros.output_buttons.is_empty());
        apply(self, &run, w, cx).unwrap();
        self.macro_test_api(false, w, cx);
        let serial = self.macros.serial;
        self.macro_tick(serial, Instant::now() + Duration::from_secs(10), w, cx);
        assert!(self.macros.running.is_none() && self.macros.controller.count() == 0);
        self.macro_test_api(true, w, cx);
        assert!(apply(self, &run, w, cx).is_err());
        review(self, w, cx);
        self.macro_button(Button::AllowApi, w, cx).unwrap();
        self.handle(Cmd::Lock, w, cx);
        assert!(apply(self, &toggle, w, cx).is_err());
        self.handle(Cmd::Lock, w, cx);
        assert!(apply(self, &run, w, cx).is_err());
        review(self, w, cx);
        self.macro_button(Button::AllowApi, w, cx).unwrap();
        self.selection.project = timed();
        assert!(apply(self, &run, w, cx).is_err());
        self.macro_test_api(false, w, cx);
        self.selection = saved;
        self.screen = screen;
        self.handle(Cmd::Page("Show"), w, cx);
    }
}
