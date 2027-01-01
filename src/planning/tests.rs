use super::model::*;
use std::time::Duration;

fn wall(day: &str) -> Wall {
    date(day).unwrap().and_hms_opt(12, 0, 0).unwrap()
}
fn tick(s: u64) -> Tick {
    Tick {
        wall: wall("2025-01-31"),
        elapsed: Duration::from_secs(s),
    }
}
fn event(from: Wall, frequency: Frequency) -> Event {
    Event {
        id: "event".into(),
        name: "Rehearsal".into(),
        from,
        to: from + chrono::Duration::hours(1),
        all_day: false,
        location: "Hall".into(),
        notes: "Set levels".into(),
        color: 0x112233,
        frequency,
        interval: 1,
        count: None,
        until: None,
        action: Trigger::Notice,
        source: None,
    }
}

#[test]
fn parse_counter_clock_and_date() {
    assert_eq!(seconds(" 1:02:03 ").unwrap(), 3723);
    assert_eq!(seconds("72:01").unwrap(), 4321);
    assert_eq!(seconds("120").unwrap(), 120);
    for v in [
        "",
        "-1",
        "1::20",
        "60:60",
        "1:60:01",
        "99:00:00:00",
        "99999999999",
    ] {
        assert!(seconds(v).is_err());
    }
    assert_eq!(label(-3723, true), "−01:02:03");
    assert_eq!(label(3723, false), "62:03");
    assert_eq!(time("12:30").unwrap(), time("12:30:00").unwrap());
    assert!(time("24:00").is_err());
    assert!(date("2025-02-29").is_err());
}
#[test]
fn play_pause_resume_preserves_fractional_time() {
    let mut run = Run::default();
    run.play(Duration::from_millis(300));
    run.play(Duration::from_millis(600));
    run.pause(Duration::from_millis(900));
    run.pause(Duration::from_secs(3));
    assert!(!run.running());
    assert_eq!(run.elapsed_at(tick(12).elapsed), Duration::from_millis(600));
    run.play(Duration::from_millis(12600));
    assert!(run.running());
    assert_eq!(run.elapsed_at(tick(13).elapsed), Duration::from_secs(1));
    assert_eq!(
        TimerSpec::default().display(&run, tick(13), &[]).label,
        "04:59"
    );
}
#[test]
fn count_both_directions_and_overflow() {
    let mut run = Run::default();
    run.play(Duration::ZERO);
    let mut t = TimerSpec {
        start: 10,
        end: 0,
        warn: Some(5),
        bar: true,
        ..TimerSpec::default()
    };
    let live = t.display(&run, tick(5), &[]);
    assert_eq!(live.progress, Some(0.5));
    assert_eq!(live.color, 0xffce56);
    assert!(!t.finished(&run, tick(9)));
    assert!(t.finished(&run, tick(10)));
    assert_eq!(t.display(&run, tick(11), &[]).label, "00:00");
    t.overflow = true;
    assert!(!t.finished(&run, tick(11)));
    assert_eq!(t.display(&run, tick(11), &[]).label, "−00:01");
    t.start = 1;
    t.end = 11;
    assert_eq!(t.value(&run, tick(11), &[]), Some((12, -1)));
    t.overflow = false;
    assert_eq!(t.value(&run, tick(11), &[]), Some((11, -1)));
}
#[test]
fn calendar_and_clock_follow_wall_time() {
    let mut t = TimerSpec {
        target: Target::Clock("12:01".into()),
        ..TimerSpec::default()
    };
    let run = Run::default();
    assert_eq!(t.display(&run, tick(1000), &[]).label, "01:00");
    t.target = Target::Event("event".into());
    assert_eq!(t.display(&run, tick(0), &[]).label, "—");
    let events = [event(
        tick(0).wall + chrono::Duration::minutes(1),
        Frequency::Daily,
    )];
    assert_eq!(t.display(&run, tick(0), &events).label, "01:00");
    t.overflow = true;
    let after = Tick {
        wall: tick(0).wall + chrono::Duration::minutes(2),
        ..tick(1000)
    };
    assert_eq!(t.display(&run, after, &events).label, "−01:00");
}
#[test]
fn month_boundaries_keep_the_original_anchor() {
    let e = event(wall("2025-01-31"), Frequency::Monthly);
    assert_eq!(e.at(1), Some(wall("2025-02-28")));
    assert_eq!(e.at(2), Some(wall("2025-03-31")));
    assert_eq!(e.next(wall("2025-03-04")), e.at(2));
    let e = event(wall("2024-02-29"), Frequency::Yearly);
    assert_eq!(e.at(1), Some(wall("2025-02-28")));
    assert_eq!(e.at(4), Some(wall("2028-02-29")));
}
#[test]
fn last_weekday_and_week_of_month_are_distinct() {
    let mut e = event(wall("2025-02-28"), Frequency::WeekOfMonth);
    assert_eq!(e.at(3), Some(wall("2025-05-23")));
    e.frequency = Frequency::LastWeekday;
    assert_eq!(e.at(3), Some(wall("2025-05-30")));
}
#[test]
fn recurring_caps_and_intervals() {
    let mut e = event(wall("2025-01-01"), Frequency::Weekly);
    e.interval = 2;
    e.count = Some(3);
    assert_eq!(e.next(wall("2025-01-03")), Some(wall("2025-01-15")));
    assert_eq!(e.last_before(wall("2099-01-01")), Some(wall("2025-01-29")));
    assert!(e.next(wall("2025-01-30")).is_none());
    e.until = Some("2025-01-15".into());
    assert!(e.at(2).is_none());
    assert_eq!(e.last_before(wall("2099-01-01")), e.at(1));
    e.interval = 0;
    assert!(e.valid().is_err());
}
#[test]
fn scheduler_fires_once_and_skips_sleep_and_pause() {
    let start = wall("2025-01-01");
    let mut s = Scheduler::new(start - chrono::Duration::seconds(2));
    let events = [event(start, Frequency::Daily)];
    assert_eq!(s.due(&events, start).len(), 1);
    assert!(s.due(&events, start).is_empty());
    s.due(&events, start - chrono::Duration::hours(1));
    assert!(s.due(&events, start).is_empty());
    assert!(
        s.due(&events, wall("2025-01-02") + chrono::Duration::minutes(5))
            .is_empty()
    );
    s.paused = true;
    assert!(s.due(&events, wall("2025-01-03")).is_empty());
    s.paused = false;
    assert_eq!(
        s.due(&events, wall("2025-01-04") + chrono::Duration::seconds(1))
            .len(),
        1
    );
}
#[test]
fn invalid_edits_and_corruption_do_not_overwrite_valid_data() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("planning.json");
    let mut lib = Library::load(&p).unwrap();
    let mut multi = event(wall("2025-02-02"), Frequency::Once);
    multi.to = wall("2025-02-05");
    assert_eq!(
        multi.overlaps(date("2025-02-03").unwrap()),
        Some(multi.from)
    );
    assert_eq!(multi.overlaps(date("2025-02-06").unwrap()), None);
    lib.events.push(multi);
    lib.save(&p).unwrap();
    let good = Library::load(&p).unwrap();
    assert_eq!(lib, good);
    lib.events.push(lib.events[0].clone());
    assert!(lib.save(&p).is_err());
    assert_eq!(Library::load(&p).unwrap(), good);
    std::fs::write(&p, "{bad").unwrap();
    assert!(Library::load(&p).is_err());
    assert_eq!(std::fs::read_to_string(p).unwrap(), "{bad");
}

// Enter the forms through the same GPUI command path as a real operator.
impl crate::Desk {
    pub fn exercise_planner(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use super::Action::*;
        use crate::Cmd::{Page, Plan};
        match step {
            0 => {
                self.handle(Plan(NewTimer), w, cx);
                let form = &self.planner.timer_form;
                form.name
                    .update(cx, |f, cx| f.set_value("Native counter", w, cx));
                form.start.update(cx, |f, cx| f.set_value("00:00", w, cx));
                form.end.update(cx, |f, cx| f.set_value("01:00", w, cx));
                self.handle(Plan(Bar), w, cx);
            }
            1 => {
                self.handle(Plan(SaveTimer), w, cx);
                let book = Library::load(&super::path()).unwrap();
                let t = book
                    .timers
                    .iter()
                    .find(|t| t.name == "Native counter")
                    .unwrap();
                assert_eq!((t.start, t.end), (0, 60));
                self.handle(Plan(Toggle(t.id.clone())), w, cx);
                self.handle(Plan(Show(t.id.clone())), w, cx);
                assert!(self.planner.running[&t.id].running());
                assert!(self.screen.named_timer.as_ref().unwrap().progress.is_some());
            }
            2 => {
                let id = self.screen.named_timer.as_ref().unwrap().id.clone();
                self.handle(Plan(Toggle(id.clone())), w, cx);
                assert!(!self.planner.running[&id].running());
                let elapsed = self.planner.running[&id].elapsed_at(self.planner.tick().elapsed);
                let request = |start| serde_json::json!({"action":"edit_timer","id":id,"key":"start","value":start});
                let saved = || {
                    Library::load(&super::path())
                        .unwrap()
                        .timers
                        .into_iter()
                        .find(|t| t.id == id)
                        .unwrap()
                        .start
                };
                assert!(self.api_request(&request("60"), w, cx).is_err());
                self.api_request(&request("5"), w, cx).unwrap();
                assert_eq!(saved(), 5);
                assert_eq!(
                    self.screen.clock(),
                    label(5 + elapsed.as_secs() as i64, true)
                );
                assert_eq!(super::value(&self.planner.timer_form.start, cx), "00:05");
                self.handle(Plan(TimerHistory(false)), w, cx);
                assert_eq!(saved(), 0);
                self.handle(Plan(TimerHistory(true)), w, cx);
                assert_eq!(saved(), 5);
                assert!(!self.planner.running[&id].running());
                assert_eq!(
                    self.planner.running[&id].elapsed_at(self.planner.tick().elapsed),
                    elapsed
                );
                self.planner
                    .timer_form
                    .name
                    .update(cx, |f, cx| f.set_value("Local draft", w, cx));
                assert!(self.api_request(&request("15"), w, cx).is_err());
                assert!(self.timer_history(false, w, cx).is_err());
                assert_eq!(
                    super::value(&self.planner.timer_form.name, cx),
                    "Local draft"
                );
                assert_eq!(saved(), 5);
                self.handle(Plan(EditTimer(id.clone())), w, cx);
                self.handle(crate::Cmd::Undo(false), w, cx);
                assert_eq!(saved(), 0);
                self.handle(Plan(Reset(id.clone())), w, cx);
                assert_eq!(self.screen.clock(), "00:00");
                self.handle(Plan(DeleteTimer(id.clone())), w, cx);
                self.handle(Plan(ConfirmTimer(id)), w, cx);
                assert!(self.screen.named_timer.is_none());
                self.handle(Page("Calendar"), w, cx);
            }
            3 => {
                self.handle(Plan(Day(date("2097-10-05").unwrap())), w, cx);
                self.handle(Plan(NewEvent), w, cx);
                self.planner
                    .event_form
                    .as_ref()
                    .unwrap()
                    .name
                    .update(cx, |f, cx| f.set_value("Sunday service", w, cx));
                self.handle(Plan(Repeat), w, cx);
                self.handle(Plan(Repeat), w, cx);
            }
            4 => {
                self.handle(Plan(SaveEvent), w, cx);
                let book = Library::load(&super::path()).unwrap();
                let e = book
                    .events
                    .iter()
                    .find(|e| e.name == "Sunday service")
                    .unwrap();
                assert_eq!(e.frequency, Frequency::Weekly);
                self.handle(Plan(EventTimer(e.id.clone())), w, cx);
                self.handle(Plan(SaveTimer), w, cx);
                let t = self
                    .planner
                    .library
                    .timers
                    .iter()
                    .find(|t| t.target == Target::Event(e.id.clone()))
                    .unwrap();
                self.handle(Plan(Show(t.id.clone())), w, cx);
                assert_ne!(self.screen.clock(), "—");
            }
            5 => {
                let id = self.screen.named_timer.as_ref().unwrap().id.clone();
                self.handle(Plan(DeleteTimer(id.clone())), w, cx);
                self.handle(Plan(ConfirmTimer(id)), w, cx);
                let id = self.planner.library.events[0].id.clone();
                self.handle(Page("Calendar"), w, cx);
                self.handle(Plan(DeleteEvent(id.clone())), w, cx);
                self.handle(Plan(ConfirmEvent(id)), w, cx);
                assert!(Library::load(&super::path()).unwrap().events.is_empty());
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

fn edit_timer(key: &str, value: serde_json::Value) -> anyhow::Result<super::TimerEdit> {
    super::TimerEdit::parse(
        &serde_json::json!({"action":"edit_timer","id":"default","key":key,"value":value}),
    )
}

#[test]
fn api_timer_rejects_unsafe_keys_values_and_unknown_local_definitions() {
    use serde_json::json;
    for key in [
        "id",
        "type",
        "paused",
        "actions",
        "startDynamic",
        "__proto__",
        "event.action",
        "name\n",
    ] {
        assert!(edit_timer(key, json!("bad")).is_err(), "{key}");
    }
    for value in [
        json!(null),
        json!(true),
        json!(-1),
        json!(315360001),
        json!(1.5),
        json!([]),
        json!({}),
        json!("5:00"),
        json!(""),
        json!("+12"),
        json!("3e2"),
        json!(" NaN "),
        json!("0".repeat(40)),
    ] {
        assert!(edit_timer("start", value.clone()).is_err(), "{value}");
        assert!(edit_timer("end", value.clone()).is_err(), "{value}");
        assert!(edit_timer("warnOffset", value.clone()).is_err(), "{value}");
    }
    for invalid in [
        "",
        "   ",
        "A\rB",
        "\u{202e}hidden",
        "\u{0000}",
        &"a".repeat(129),
    ] {
        assert!(edit_timer("name", json!(invalid)).is_err());
        assert!(super::TimerEdit::parse(&json!({"id":invalid,"key":"warn","value":true})).is_err());
    }
    for key in ["warn", "showHours", "overflow", "warnFlash"] {
        assert!(edit_timer(key, json!("false")).is_err());
        assert!(edit_timer(key, json!(1)).is_err());
    }
    for css in ["red", "#FFF", "ff0000", "#12345678", "#00ZZ00", "#abcd+1"] {
        assert!(edit_timer("warnColor", json!(css)).is_err());
    }
    assert!(edit_timer("viewType", json!("circle")).is_err());
    assert!(edit_timer("warnOffset", json!(0)).is_err());
    assert!(
        edit_timer("start", json!(0))
            .unwrap()
            .propose(&Library::default())
            .is_err()
    );
    let mut lib = Library::default();
    lib.timers.clear();
    assert!(
        edit_timer("name", json!("New name"))
            .unwrap()
            .propose(&lib)
            .is_err()
    );
    assert!(lib.timers.is_empty());
}

#[test]
fn api_counter_changes_preserve_elapsed_and_paused_time_and_warning_offset() {
    use serde_json::json;
    let mut lib = Library::default();
    let mut run = Run::default();
    run.play(Duration::ZERO);
    for (key, value) in [
        ("name", json!(" Stage ① ")),
        ("start", json!(" 60 ")),
        ("end", json!(5)),
        ("warnOffset", json!(12)),
        ("warn", json!(true)),
        ("warnColor", json!("#10aB3F")),
        ("overflowColor", json!("#2030CC")),
        ("warnFlash", json!(true)),
        ("overflow", json!(true)),
        ("showHours", json!(false)),
        ("viewType", json!("line")),
    ] {
        let (old, next) = edit_timer(key, value).unwrap().propose(&lib).unwrap();
        assert_eq!(old, lib.timers[0]);
        lib.timers[0] = next;
    }
    let saved = &lib.timers[0];
    assert_eq!(saved.name, "Stage ①");
    assert_eq!(saved.warn, Some(12));
    assert!(saved.flash && !saved.hours && saved.overflow && saved.bar);
    assert_eq!(saved.display(&run, tick(45), &[]).color, 0x10ab3f);
    assert_eq!(saved.display(&run, tick(57), &[]).color, 0x2030cc);
    assert!(run.running());
    run.pause(Duration::from_millis(5500));
    let (_, next) = edit_timer("start", json!("1"))
        .unwrap()
        .propose(&lib)
        .unwrap();
    assert_eq!(next.value(&run, tick(100), &[]), Some((6, -1)));
    assert_eq!(
        run.elapsed_at(tick(100).elapsed),
        Duration::from_millis(5500)
    );
    let (_, off) = edit_timer("warn", json!(false))
        .unwrap()
        .propose(&lib)
        .unwrap();
    assert_eq!(off.warn, None);
    lib.timers[0] = off;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("planning.json");
    lib.save(&path).unwrap();
    let loaded = Library::load(&path).unwrap();
    let (_, restored) = edit_timer("warn", json!(true))
        .unwrap()
        .propose(&loaded)
        .unwrap();
    assert_eq!(restored.warn, Some(12));
    assert_eq!(restored.warn_color, Some(0x10ab3f));
}

#[test]
fn api_deadlines_restrict_targets_and_never_modify_event_actions() {
    use serde_json::json;
    let mut lib = Library::default();
    for invalid in ["25:00", "12:61", "09:00:60", "1:2", "12:30:20Z"] {
        assert!(edit_timer("time", json!(invalid)).is_err());
    }
    let edit = edit_timer("time", json!("12:30")).unwrap();
    assert!(edit.clone().propose(&lib).is_err());
    lib.timers[0].target = Target::Clock("12:00".into());
    assert!(
        edit_timer("start", json!(42))
            .unwrap()
            .propose(&lib)
            .is_err()
    );
    let (_, changed) = edit.propose(&lib).unwrap();
    assert_eq!(changed.target, Target::Clock("12:30:00".into()));
    let mut e = event(wall("2027-05-03"), Frequency::Once);
    e.action = Trigger::Next;
    lib.events.push(e.clone());
    let change = edit_timer("event", json!("event")).unwrap();
    assert!(change.clone().propose(&lib).is_err());
    lib.timers[0].target = Target::Event("old".to_owned());
    assert!(
        edit_timer("event", json!("missing"))
            .unwrap()
            .propose(&lib)
            .is_err()
    );
    let (_, new) = change.propose(&lib).unwrap();
    assert_eq!(new.target, Target::Event("event".into()));
    assert_eq!(lib.events, [e]);
}
