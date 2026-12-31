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
