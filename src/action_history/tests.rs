use super::{Action, Event, History, Input, MAX, Source, view::elapsed};
use freeshow_controls::Kind;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn groups_only_adjacent_same_source_actions_and_uses_latest_time() {
    let mut h = History::default();
    let event = Event::new(Source::Functions, "clear_slide");
    let now = UNIX_EPOCH + Duration::from_secs(5000);
    h.record_at(event, UNIX_EPOCH);
    h.record_at(event, now);
    assert_eq!(h.0.len(), 1);
    assert_eq!(h.0[0].time, now);
    assert_eq!(h.0[0].title(), "Clear slide (×2)");
    h.api("clear_slide");
    h.record(event);
    assert_eq!(h.0.len(), 3);
    assert_eq!(h.last(), Some((Source::Functions, "clear_slide", 1)));
    h.0[0].count = u64::MAX;
    h.record(event);
    assert_eq!(h.0[0].count, u64::MAX);
}
#[test]
fn oldest_group_expires_and_clear_resets_coalescing() {
    let mut h = History::default();
    h.api("run_action");
    for i in 0..MAX {
        h.api(if i % 2 == 0 {
            "previous_slide"
        } else {
            "next_slide"
        });
    }
    assert_eq!(h.0.len(), 200);
    assert_eq!(h.0.back().unwrap().event.name, "previous_slide");
    h.clear();
    assert_eq!(h.last(), None);
    h.api("next_slide");
    assert_eq!(h.last(), Some((Source::Api, "next_slide", 1)));
}
#[test]
fn never_retain_private_names_osc_paths_midi_devices_or_unsupported_wire_keys() {
    let mut h = History::default();
    let secret = "PRIVATE-SYNTHETIC-ARGUMENT";
    h.api(secret);
    h.api("get_active_slide");
    h.api("next_slide:private");
    assert!(h.0.is_empty());
    h.record(Event::signal(
        &Input::Osc(format!("/{secret}")),
        &Action::NamedSlide(secret.into()),
    ));
    assert_eq!(h.last(), Some((Source::Osc, "name_select_slide", 1)));
    let key = Input::Midi {
        device: secret.into(),
        kind: Kind::NoteOn,
        channel: 1,
        number: 5,
    };
    h.record(Event::signal(
        &key,
        &Action::Timer {
            action: secret.into(),
            key: secret.into(),
        },
    ));
    assert_eq!(h.last(), Some((Source::Midi, "timer_control", 1)));
    assert!(!format!("{:?}", h.0).contains(secret));
}
#[test]
fn grouped_rows_distinguish_slide_instructions_from_remote_and_automatic() {
    let mut h = History::default();
    h.attached(&crate::actions::Actions {
        clear_audio: true,
        clear_overlays: false,
        stop_timers: true,
        clear_background: false,
        next_after_media: true,
        audio: Some("private.wav".into()),
    });
    assert_eq!(h.0.len(), 2);
    assert_eq!(h.last(), Some((Source::Slide, "stop_timers", 1)));
    h.remote(crate::remote::Action::Next);
    h.automatic();
    assert_eq!(h.last(), Some((Source::Automatic, "next_slide", 1)));
    assert_eq!(h.0[1].event.source, Source::Remote);
}
#[test]
fn relative_times_tolerate_wall_clock_changes() {
    let time = UNIX_EPOCH + Duration::from_secs(60);
    assert_eq!(elapsed(UNIX_EPOCH, time), "Just now");
    for (seconds, expected) in [
        (3, "3s ago"),
        (70, "1m ago"),
        (7200, "2h ago"),
        (86400, "1d ago"),
    ] {
        assert_eq!(elapsed(time + Duration::from_secs(seconds), time), expected);
    }
}
