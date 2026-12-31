use super::*;
use chrono::{Duration, Local, TimeZone, Utc};
use recurrence::Zone;

fn cal(block: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:concert@example.org\r\n{block}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}
fn event(block: &str) -> Event {
    read::decode(cal(block).as_bytes()).unwrap().remove(0)
}
fn wall(value: &str) -> Wall {
    Wall::parse_from_str(value, "%Y-%m-%d %H:%M").unwrap()
}
fn utc(value: &str) -> Wall {
    Local.from_utc_datetime(&wall(value)).naive_local()
}

#[test]
fn escaped_utf8_folding_and_event_duration_roundtrip() {
    let mut e = event(
        "DTSTART:20250701T104500\r\nDURATION:PT1H30M\r\nSUMMARY:Morning\\, spoken\r\n  word\r\nLOCATION:Room\\; west\r\nDESCRIPTION:Line one\\nLine two\\\\music",
    );
    assert_eq!(e.name, "Morning, spoken word");
    assert_eq!(e.notes, "Line one\nLine two\\music");
    assert_eq!(e.location, "Room; west");
    assert_eq!(e.to, wall("2025-07-01 12:15"));
    e.name.push_str(&"🎶礼拝 — música ".repeat(12));
    e.notes.push_str("\r\nBEGIN:VALARM\r\nACTION:DISPLAY");
    let bytes = write::encode(&[e.clone()]).unwrap();
    let raw = std::str::from_utf8(&bytes).unwrap();
    assert!(raw.ends_with("END:VCALENDAR\r\n"));
    assert!(!raw.contains("\r\nBEGIN:VALARM"));
    assert!(raw.split("\r\n").all(|l| l.len() <= 75));
    let copy = read::decode(&bytes).unwrap().remove(0);
    assert_eq!(e.name, copy.name);
    assert_eq!(e.notes.replace("\r\n", "\n"), copy.notes);
    assert_eq!(e.source, copy.source);
}
#[test]
fn all_day_dates_have_an_exclusive_end_and_missing_end_means_one_day() {
    let e = event("DTSTART;VALUE=DATE:20240628\nDTEND;VALUE=DATE:20240701");
    assert!(e.all_day);
    assert_eq!(e.to.date(), date("2024-06-30").unwrap());
    assert!(e.overlaps(date("2024-07-01").unwrap()).is_none());
    assert!(e.overlaps(date("2024-06-29").unwrap()).is_some());
    let round = read::decode(&write::encode(&[e.clone()]).unwrap())
        .unwrap()
        .remove(0);
    assert_eq!(e.to, round.to);
    let e = event("DTSTART;VALUE=DATE:20240701");
    assert_eq!((e.to - e.from).num_seconds(), 86399);
    let e = event("DTSTART:20240701T220000\nDTEND:20240702T000000");
    assert!(e.overlaps(date("2024-07-02").unwrap()).is_none());
}
#[test]
fn daylight_saving_recurrence_uses_source_wall_time() {
    let e = event(
        "DTSTART;TZID=\"America/New_York\":20250302T090000\nDTEND;TZID=America/New_York:20250302T100000\nRRULE:FREQ=WEEKLY;COUNT=3",
    );
    assert_eq!(e.from, utc("2025-03-02 14:00"));
    assert_eq!(
        e.next(e.from + Duration::hours(1)),
        Some(utc("2025-03-09 13:00"))
    );
    assert_eq!(
        e.last_before(utc("2025-06-01 10:00")),
        Some(utc("2025-03-16 13:00"))
    );
    assert_eq!(e.next(utc("2025-03-17 10:00")), None);
    let round = read::decode(&write::encode(&[e.clone()]).unwrap())
        .unwrap()
        .remove(0);
    assert_eq!(e.source, round.source);
}
#[test]
fn rejects_dst_gaps_ambiguous_times_and_unknown_zones() {
    let ny = Zone::try_from("America/New_York".to_owned()).unwrap();
    assert!(
        ny.local(wall("2025-03-09 02:30"))
            .unwrap_err()
            .to_string()
            .contains("Nonexistent")
    );
    assert!(
        ny.local(wall("2025-11-02 01:30"))
            .unwrap_err()
            .to_string()
            .contains("Ambiguous")
    );
    for body in [
        "DTSTART;TZID=Europe/Oslo:20250330T023000",
        "DTSTART;TZID=America/New_York:20251102T013000",
        "DTSTART;TZID=Fake/Island:20250212T110000",
        "DTSTART;TZID=America/New_York:20251102T063000Z",
    ] {
        assert!(read::decode(cal(body).as_bytes()).is_err());
    }
    let e = event("DTSTART:20251102T063000Z");
    assert_eq!(
        e.from,
        Utc.from_utc_datetime(&wall("2025-11-02 06:30"))
            .with_timezone(&Local)
            .naive_local()
    );
}
#[test]
fn weekly_multiple_days_intervals_count_exclusions_and_extra_dates() {
    let e = event(
        "DTSTART:20250106T120000\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=4;WKST=SU\nEXDATE:20250108T120000,20250122T120000\nRDATE:20250124T120000",
    );
    assert_eq!(
        e.next(wall("2025-01-07 00:00")),
        Some(wall("2025-01-20 12:00"))
    );
    assert_eq!(
        e.last_before(wall("2025-01-23 00:00")),
        Some(wall("2025-01-20 12:00"))
    );
    assert_eq!(
        e.next(wall("2025-01-21 00:00")),
        Some(wall("2025-01-24 12:00"))
    );
    assert_eq!(e.next(wall("2025-02-01 00:00")), None);
    let round = read::decode(&write::encode(&[e.clone()]).unwrap())
        .unwrap()
        .remove(0);
    assert_eq!(e.source, round.source);
}
#[test]
fn monthly_weekday_and_leap_year_series_follow_ical() {
    let e = event("DTSTART:20250131T090000\nRRULE:FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20250328T090000");
    assert_eq!(
        e.next(wall("2025-02-01 00:00")),
        Some(wall("2025-02-28 09:00"))
    );
    assert_eq!(
        e.last_before(wall("2025-04-01 00:00")),
        Some(wall("2025-03-28 09:00"))
    );
    let e = event("DTSTART:20240229T120000\nRRULE:FREQ=YEARLY;COUNT=2");
    assert_eq!(
        e.next(wall("2024-03-01 00:00")),
        Some(wall("2028-02-29 12:00"))
    );
    let e = event("DTSTART:20250131T120000\nRRULE:FREQ=MONTHLY;COUNT=2");
    assert_eq!(
        e.next(wall("2025-02-01 00:00")),
        Some(wall("2025-03-31 12:00"))
    );
}
#[test]
fn calendar_import_never_runs_actions_and_does_not_overwrite_native_events() {
    let mut incoming = event(
        "DTSTART:20260101T120000\nSUMMARY:Service\nX-FREESHOW-ACTION:Clear\nBEGIN:VALARM\nACTION:AUDIO\nATTACH:file:///missing.wav\nTRIGGER:-PT1M\nEND:VALARM",
    );
    assert_eq!(incoming.action, Trigger::Notice);
    let mut scheduler = Scheduler::new(incoming.from - Duration::seconds(1));
    assert!(scheduler.due(&[incoming.clone()], incoming.from).is_empty());
    incoming.action = Trigger::Clear;
    assert!(incoming.valid().is_err());
    assert!(
        scheduler
            .due(&[incoming.clone()], incoming.from + Duration::seconds(1))
            .is_empty()
    );
    incoming.source = None;
    let native_uid = write::uid(&incoming);
    let bytes = write::encode(&[incoming.clone()]).unwrap();
    let imported = read::decode(&bytes).unwrap();
    assert_eq!(imported[0].action, Trigger::Notice);
    assert_eq!(write::uid(&imported[0]), native_uid);
    let mut library = Library::default();
    library.events.push(incoming);
    assert_eq!(merge(&mut library, imported), (0, 0));
    assert_eq!(library.events[0].action, Trigger::Clear);
}
#[test]
fn reimport_updates_by_uid_and_preserves_timer_references() {
    let mut library = Library::default();
    assert_eq!(
        merge(
            &mut library,
            vec![event("DTSTART:20250101T100000\nSUMMARY:Old")]
        ),
        (1, 0)
    );
    let old = library.events[0].id.clone();
    library.timers[0].target = Target::Event(old.clone());
    assert_eq!(
        merge(
            &mut library,
            vec![event("DTSTART:20250101T110000\nSUMMARY:Updated")]
        ),
        (0, 1)
    );
    assert_eq!(library.events[0].id, old);
    assert_eq!(library.events[0].name, "Updated");
    let temp = tempfile::tempdir().unwrap();
    let p = temp.path().join("planning.json");
    library.save(&p).unwrap();
    assert_eq!(Library::load(&p).unwrap(), library);
}
#[test]
fn rejects_malformed_or_unsupported_calendars_without_partial_results() {
    for bad in [
        "DTSTART:20250230T130000",
        "DTSTART:20250101T130000\nDTEND:20250101T120000",
        "DTSTART:20250101T130000\nDTSTART:20250101T140000",
        "DTSTART:20250101T130000\nRRULE:FREQ=DAILY;COUNT=0",
        "DTSTART:20250101T130000\nRRULE:FREQ=WEEKLY;INTERVAL=0",
        "DTSTART:20250101T130000\nRRULE:FREQ=MONTHLY;BYDAY=9FR",
        "DTSTART:20250101T130000\nRRULE:FREQ=DAILY;COUNT=3;UNTIL=20250201T130000",
        "DTSTART:20250101T130000\nRRULE:FREQ=MINUTELY",
        "DTSTART:20250101T130000\nDURATION:P-3D",
        "DTSTART:20250101T130000\nEND:VCALENDAR",
        "DTSTART:20250101T130000\nBEGIN:VALARM",
    ] {
        assert!(read::decode(cal(bad).as_bytes()).is_err(), "{bad}");
    }
    assert!(read::decode(&[0xff, 0xfe]).is_err());
}

#[test]
fn native_series_returns_with_its_clamping_and_safe_metadata() {
    let mut local =
        event("DTSTART:20250131T100000\nDTEND:20250131T110000\nSUMMARY:Monthly sound check");
    local.source = None;
    local.action = Trigger::Show("internal-project-id".into());
    local.frequency = Frequency::Monthly;
    local.until = Some("2025-04-30".into());
    let wire = write::encode(&[local.clone()]).unwrap();
    assert!(
        !std::str::from_utf8(&wire)
            .unwrap()
            .contains("internal-project-id")
    );
    let imported = read::decode(&wire).unwrap().remove(0);
    for day in [
        "2025-02-01 12:00",
        "2025-03-01 12:00",
        "2025-04-01 12:00",
        "2025-05-01 12:00",
    ] {
        assert_eq!(imported.next(wall(day)), local.next(wall(day)));
    }
    assert_eq!(imported.action, Trigger::Notice);
}

#[test]
fn utc_until_and_month_day_filters_are_inclusive() {
    let e = event(
        "DTSTART;TZID=Europe/Oslo:20250131T090000\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1;UNTIL=20250331T070000Z",
    );
    assert_eq!(
        e.next(utc("2025-02-01 00:00")),
        Some(utc("2025-02-28 08:00"))
    );
    assert_eq!(
        e.next(utc("2025-03-01 00:00")),
        Some(utc("2025-03-31 07:00"))
    );
    assert_eq!(e.next(utc("2025-03-31 07:01")), None);
}

#[test]
fn reject_unreachable_recurrence_filters() {
    for rule in [
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=31",
        "FREQ=DAILY;INTERVAL=7;BYDAY=MO",
    ] {
        let s = cal(&format!("DTSTART:20250101T120000\nRRULE:{rule}"));
        assert!(read::decode(s.as_bytes()).is_err());
    }
}
