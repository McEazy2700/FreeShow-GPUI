use super::*;
use crate::{Cmd, Project, json};
use chrono::TimeZone;
fn sample(items: V, manifest: V) -> Project {
    let mut p = Project::empty();
    let mut s = Show::new("Rehearsal", &[("Verse", ""), ("Chorus", "Sing")]);
    let key = s.cues[0].id.clone();
    s.data["slides"][&key]["items"] = items;
    s.compile().unwrap();
    p.shows[0] = Arc::new(s);
    p.interchange_data = Some(Arc::new(json!({"manifest":manifest})));
    p
}
fn now() -> DateTime<Local> {
    Local
        .with_ymd_and_hms(2027, 5, 7, 10, 0, 0)
        .single()
        .unwrap()
}
fn resolve(p: &Project) -> Arc<Cue> {
    crate::dynamic::Source::new(p, 0, 0, false)
        .unwrap()
        .resolve(0, now(), None)
}
#[test]
fn imported_timer_views_use_stored_definitions_and_preserve_original_json() {
    let items = json!([
        {"type":"timer","timerId":"t","timer":{"showHours":false}},
        {"type":"timer","timer":{"id":"t","viewType":"line"}},
        {"type":"timer","timer":{"id":"t","viewType":"circle","circleMask":true}}
    ]);
    let p = sample(
        items.clone(),
        json!({"timers":{"t":{"type":"counter","start":8000,"end":0,"value":4000,"warn":true,"warnOffset":4000,"warnColor":"#ff3366"}}}),
    );
    let cue = resolve(&p);
    let val = |i: usize| from_layer(&cue.layers[i]).unwrap();
    assert_eq!(val(0).caption, "66:40");
    assert!(matches!(val(0).face, Face::Text(Some(0xff3366))));
    assert!(matches!(val(1).face, Face::Bar(0.5, None)));
    assert!(matches!(val(2).face, Face::Circle(0.5, true)));
    assert_eq!(p.shows[0].data["slides"][&cue.id]["items"], items);
    assert_eq!(timer::label(90061, true, false), "1, 1:01:01");
    assert_eq!(timer::label(-62, false, false), "-1:02");
}
#[test]
fn dynamic_timer_field_is_reevaluated_on_the_frozen_source() {
    let mut p = sample(
        json!([{"type":"timer","timer":{"id":"t"}}]),
        json!({"timers":{"t":{"startDynamic":"{time_seconds}"}}}),
    );
    let s = crate::dynamic::Source::new(&p, 0, 0, true).unwrap();
    p.shows.clear();
    let a = s.resolve(0, now() + chrono::Duration::seconds(7), None);
    let b = s.resolve(0, now() + chrono::Duration::seconds(9), None);
    assert_eq!(stage_text(&a.layers[0]), Some("00:07"));
    assert_eq!(stage_text(&b.layers[0]), Some("00:09"));
    assert_eq!(stage_text(&a.layers[0]), Some("00:07"));
}
#[test]
fn overnight_event_ranges_include_overlaps_and_apply_saved_limits() {
    let data = json!({"maxEvents":2,"justOneDay":true,"enableStartDate":true,"startDate":"2027-05-07","fromTime":"22:00","toTime":"02:00"});
    let p = sample(
        json!([{"type":"events","events":data}]),
        json!({"events":{
            "a":{"type":"event","name":"First","from":"2027-05-07T21:30:00","to":"2027-05-07T22:10:00","time":true,"location":"Hall","notes":"Sound check"},
            "b":{"type":"event","name":"Second","from":"2027-05-08T00:05:00"},
            "c":{"type":"event","name":"Third","from":"2027-05-08T01:00:00"},
            "d":{"type":"event","name":"Outside","from":"2027-05-08T10:00:00"},
            "e":{"type":"trigger","name":"Action","from":"2027-05-07T23:00:00"}
        }}),
    );
    let cue = resolve(&p);
    assert_eq!(
        stage_text(&cue.layers[0]),
        Some("21:30 First – Hall\n    Sound check\nSecond")
    );
    let mut bad = data;
    bad["fromTime"] = json!("35:00");
    assert!(Window::read(&bad, now().naive_local()).is_err());
    assert!(Window::read(&json!({"startDaysFromToday":i64::MIN}), now().naive_local()).is_err());
}
#[test]
fn trackers_follow_project_and_group_state_without_changing_lyrics() {
    let mut p = sample(
        json!([
            {"type":"slide_tracker","tracker":{"type":"number"}},
            {"type":"slide_tracker","tracker":{"type":"bar"}},
            {"type":"slide_tracker","tracker":{"type":"group","oneLetter":true}},
            {"type":"slide_tracker","tracker":{"type":"project"}}
        ]),
        json!({}),
    );
    p.shows
        .push(Arc::new(Show::new("Talk", &[("Welcome", "Hello")])));
    let s = crate::dynamic::Source::new(&p, 0, 0, true).unwrap();
    p.shows.clear();
    let cue = s.resolve(0, now(), None);
    assert_eq!(cue.text, "");
    assert_eq!(stage_text(&cue.layers[0]), Some("1/2"));
    assert!(matches!(
        from_layer(&cue.layers[1]).unwrap().face,
        Face::Bar(0.5, _)
    ));
    assert_eq!(stage_text(&cue.layers[2]), Some("V"));
    let Face::Strip(rows, _) = &from_layer(&cue.layers[3]).unwrap().face else {
        panic!()
    };
    assert_eq!(rows, &[("Rehearsal".into(), true), ("Talk".into(), false)]);
}
#[test]
fn edits_are_atomic_and_keep_unrelated_item_options() {
    let mut items =
        vec![json!({"type":"events","events":{"extra":"preserve"},"style":"opacity:0.85;"})];
    let original = items.clone();
    assert!(
        write(
            &mut items,
            Some(0),
            Change::Schedule,
            ["bad date".into(), String::new()]
        )
        .is_err()
    );
    assert_eq!(items, original);
    write(
        &mut items,
        Some(0),
        Change::Schedule,
        ["2027-05-05 09:00".into(), "21:00-02:00".into()],
    )
    .unwrap();
    assert_eq!(items[0]["events"]["startTime"], "09:00");
    assert_eq!(items[0]["events"]["extra"], "preserve");
    write(
        &mut items,
        Some(0),
        Change::Frame("Top"),
        Default::default(),
    )
    .unwrap();
    assert!(string(&items[0]["style"]).contains("opacity:0.85"));
    items[0]["locked"] = json!(true);
    assert!(write(&mut items, Some(0), Change::Days(1), Default::default()).is_err());
}
impl Desk {
    pub(crate) fn indicators_check(&mut self, w: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.undo.clone(),
            self.redo.clone(),
            self.page,
            self.drawer,
        );
        self.handle(Cmd::Page("Edit"), w, cx);
        let (id, _) = self.planner.timer_choices().next().unwrap();
        let id = id.to_owned();
        let expected = timer::label(self.planner.dynamic_timer(&id).unwrap().0, true, true);
        self.execute(Cmd::Indicator(None, Change::New("timer")), w, cx)
            .unwrap();
        let i = self.cue().layers.last().unwrap().item;
        self.execute(Cmd::Indicator(Some(i), Change::Timer(id)), w, cx)
            .unwrap();
        self.execute(Cmd::Indicator(None, Change::New("slide_tracker")), w, cx)
            .unwrap();
        self.execute(Cmd::Indicator(None, Change::New("events")), w, cx)
            .unwrap();
        let mut preview = self.cue().clone();
        self.indicator_preview(&mut preview);
        let captions = preview
            .layers
            .iter()
            .filter_map(from_layer)
            .map(|v| v.caption.clone())
            .collect::<Vec<_>>();
        assert_eq!(captions.len(), 3);
        assert_eq!(captions[0], expected);
        assert_eq!(captions[1], "1/5");
        self.screen.named_timer = None;
        self.planner.slide(
            &self.selection.project,
            self.selection.show,
            self.selection.cue,
            &mut self.screen,
        );
        assert!(
            self.screen.named_timer.is_none(),
            "A native timer item should not also add a global overlay"
        );
        self.execute(Cmd::RemoveWidget(i), w, cx).unwrap();
        (
            self.selection,
            self.screen,
            self.undo,
            self.redo,
            self.page,
            self.drawer,
        ) = saved;
        self.writer.enqueue(self.project());
        self.reset_editor(w, cx);
        self.sync(cx);
    }
}
