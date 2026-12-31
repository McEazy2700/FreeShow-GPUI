//! No tests in this module contact a calendar server.
use super::{
    Command, Desk, Feeds, Stage,
    client::{self, Link},
    model::*,
    review::{Change, Owned, Review},
};
use crate::Cmd;
use std::sync::{Arc, atomic::AtomicBool};

const LINK: &str = "webcal://feeds.invalid/private/secret-key.ics?secret=not-a-real-credential";
fn link() -> Arc<Link> {
    Arc::new(Link::parse(LINK).unwrap())
}
fn event(name: &str, uid: &str) -> String {
    format!(
        "BEGIN:VEVENT\nUID:{uid}\nDTSTART:20301120T104500\nDTEND:20301120T114500\nSUMMARY:{name}\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT5M\nDESCRIPTION:Not an action\nEND:VALARM\nEND:VEVENT\n"
    )
}
fn parse(payload: &str) -> Vec<Event> {
    client::decode(format!("BEGIN:VCALENDAR\nVERSION:2.0\n{payload}END:VCALENDAR\n").as_bytes())
        .unwrap()
}
fn review(l: &Library, owned: Owned, entries: &str) -> Review {
    Review::new(link(), l.clone(), owned, parse(entries)).unwrap()
}
fn bootstrap() -> (Library, Owned) {
    let old = Library::default();
    let pending = review(
        &old,
        Owned::default(),
        &(event("Alpha", "a") + &event("Beta", "b")),
    );
    assert_eq!(pending.counts, [2, 0, 0, 0]);
    assert!(old.events.is_empty());
    let (l, source) = pending.prepare();
    (l, source.owned)
}
#[test]
fn refresh_review_stages_changes_preserves_ids_and_never_serializes_a_subscription() {
    let (l, owned) = bootstrap();
    let id = l
        .events
        .iter()
        .find(|e| e.name == "Alpha")
        .unwrap()
        .id
        .clone();
    let imported = event("New title", "a");
    let mut preview = review(&l, owned, &imported);
    assert_eq!(preview.counts, [0, 1, 0, 1]);
    assert_eq!(preview.removed(), 0);
    assert!(l.events.iter().any(|e| e.name == "Alpha"));
    assert!(
        preview
            .changes
            .iter()
            .any(|c| matches!(c, Change::Missing(_)))
    );
    preview.cleanup = true;
    assert_eq!(preview.removed(), 1);
    preview.verify(&l, &[]).unwrap();
    let (after, src) = preview.prepare();
    assert_eq!(after.events.len(), 1);
    assert_eq!(after.events[0].id, id);
    assert_eq!(after.events[0].name, "New title");
    assert_eq!(after.events[0].action, Trigger::Notice);
    assert!(after.events[0].source.is_some());
    let serialized = serde_json::to_string(&after).unwrap();
    assert!(
        !serialized.contains("secret")
            && !serialized.contains("feeds.invalid")
            && !serialized.contains("Not an action")
    );
    let again = review(&after, src.owned, &imported);
    assert_eq!(again.equal, 1);
    assert!(again.changes.is_empty());
}
#[test]
fn protect_local_events_edits_and_other_feeds_from_missing_cleanup() {
    let (mut l, owned) = bootstrap();
    l.events[1].notes = "Local notes".into();
    let mut native = l.events[0].clone();
    native.source = None;
    native.id = "operator".into();
    native.action = Trigger::Next;
    l.events.push(native.clone());
    let preview = review(
        &l,
        owned,
        &(event("replacement", "a") + &event("other", "operator@freeshow-gpui")),
    );
    assert_eq!(preview.counts, [0, 1, 0, 0]);
    assert_eq!(preview.skipped, 1);
    assert!(preview.after.events.contains(&native));
    let another = review(&l, Owned::default(), &event("Other", "other"));
    assert_eq!(another.counts, [1, 0, 0, 0]);
    assert_eq!(another.prepare().1.owned.len(), 1);
}
#[test]
fn stale_reviews_and_unlinking_timer_targets_are_rejected() {
    let (mut l, owned) = bootstrap();
    let key = l.events[1].id.clone();
    l.timers[0].target = Target::Event(key);
    let mut preview = review(&l, owned, &event("A", "a"));
    preview.verify(&l, &[]).unwrap();
    preview.cleanup = true;
    assert!(preview.verify(&l, &[]).is_err());
    preview.cleanup = false;
    l.events[0].notes = "Changed after review".into();
    assert!(preview.verify(&l, &[]).is_err());
}
#[test]
fn replacement_of_a_series_previews_removed_overrides_and_checks_timers() {
    let base = "BEGIN:VEVENT\nUID:r\nDTSTART:20310101T100000\nRRULE:FREQ=DAILY;COUNT=4\nSUMMARY:Series\nEND:VEVENT\n";
    let detached = "BEGIN:VEVENT\nUID:r\nRECURRENCE-ID:20310102T100000\nDTSTART:20310102T120000\nSUMMARY:Moved\nEND:VEVENT\n";
    let (mut l, src) = review(
        &Library::default(),
        Owned::default(),
        &format!("{base}{detached}"),
    )
    .prepare();
    let preview = review(&l, src.owned.clone(), base);
    assert_eq!(preview.counts, [0, 1, 1, 0]);
    assert_eq!(preview.removed(), 1);
    l.timers[0].target = Target::Event(l.events[1].id.clone());
    assert!(Review::new(link(), l, src.owned, parse(base)).is_err());
}
#[test]
fn scheduled_actions_never_enter_a_feed_review() {
    let mut incoming = parse(&event("Attempt", "a"));
    incoming[0].action = Trigger::Clear;
    assert!(Review::new(link(), Library::default(), Owned::default(), incoming).is_err());
    let (l, _) = bootstrap();
    let t = l.events[0].from;
    let mut scheduler = Scheduler::new(t - chrono::Duration::seconds(1));
    assert!(scheduler.due(&l.events, t).is_empty());
}
#[test]
fn pending_cancellation_prevents_a_late_download_from_becoming_a_review() {
    let mut feeds = Feeds::default();
    let old = Arc::new(AtomicBool::new(false));
    feeds.stage = Stage::Busy(old.clone());
    assert!(feeds.active(&old));
    feeds.close();
    let fresh = Arc::new(AtomicBool::new(false));
    feeds.stage = Stage::Busy(fresh.clone());
    assert!(!feeds.active(&old));
    assert!(feeds.active(&fresh));
    feeds.close();
    assert!(!feeds.active(&fresh));
}
impl Desk {
    pub(crate) fn exercise_subscriptions(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use Command::*;
        let cmd = |op| Cmd::Plan(super::super::Action::Feed(op));
        assert!(crate::operator::DATA.get().is_some());
        let uid = "feed-synthetic@feeds.invalid";
        let simulated = |d: &mut Desk, name: &str| {
            let Stage::Confirm(link) = &d.planner.feeds.stage else {
                panic!("Missing host confirmation")
            };
            assert_eq!(link.host, "feeds.invalid");
            let pending = review(
                &d.planner.library,
                d.planner
                    .feeds
                    .sources
                    .first()
                    .map(|s| s.owned.clone())
                    .unwrap_or_default(),
                &event(name, uid),
            );
            d.planner.feeds.stage = Stage::Check(Box::new(pending));
        };
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Cmd::Page("Calendar"), w, cx);
                self.handle(cmd(Open), w, cx);
                let Stage::Input(field) = &self.planner.feeds.stage else {
                    panic!("No link input")
                };
                field.update(cx, |v, cx| v.set_value(LINK, w, cx));
            }
            1 => {
                self.handle(cmd(Prepare), w, cx);
                assert!(matches!(self.planner.feeds.stage, Stage::Confirm(_)));
                assert!(self.planner.feeds.sources.is_empty());
            }
            2 => {
                simulated(self, "Session event 1");
                assert!(
                    !self
                        .planner
                        .library
                        .events
                        .iter()
                        .any(|e| e.name == "Session event 1")
                );
                cx.notify();
            }
            3 => {
                self.handle(cmd(Apply), w, cx);
                assert_eq!(self.planner.feeds.sources.len(), 1);
                self.handle(cmd(Open), w, cx);
                self.handle(cmd(Refresh(0)), w, cx);
                simulated(self, "Session event 2");
                cx.notify();
            }
            _ => {
                self.handle(cmd(Cancel), w, cx);
                self.handle(cmd(Forget(0)), w, cx);
                assert!(self.planner.feeds.sources.is_empty());
                assert!(
                    self.planner
                        .library
                        .events
                        .iter()
                        .any(|e| e.name == "Session event 1")
                );
                assert!(
                    !self
                        .planner
                        .library
                        .events
                        .iter()
                        .any(|e| e.name == "Session event 2")
                );
                self.handle(cmd(Close), w, cx);
                self.planner
                    .update(|l| {
                        l.events
                            .retain(|e| !e.source.as_ref().is_some_and(|s| s.uid == uid))
                    })
                    .unwrap();
                self.handle(Cmd::Page("Show"), w, cx);
            }
        }
        assert!(!self.status.contains("secret"));
    }
}
