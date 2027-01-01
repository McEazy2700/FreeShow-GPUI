use super::{sequence::*, style::Styles};
use crate::{Project, Show, V, json};
use std::sync::Arc;

fn project() -> Project {
    let mut p = Project::empty();
    p.shows[0] = Arc::new(Show::new(
        "Rehearsal",
        &[
            ("Opening", "Welcome"),
            ("Verse", "Verse"),
            ("End", "Goodbye"),
        ],
    ));
    p
}
#[test]
fn timecodes() {
    for t in [0, 10, 870, 1000, 61000, 3_659_990, 86_400_000] {
        assert_eq!(parse(&clock(t)).unwrap(), t);
    }
    assert_eq!(parse("1.5").unwrap(), 1500);
    assert_eq!(parse("1;5").unwrap(), 1050);
    assert_eq!(parse("2:03;45").unwrap(), 123450);
    for s in [
        "",
        "00:72",
        "25:00:00",
        "10099999999999999",
        "-1",
        "1::5",
        "1.0008",
        "0:0:0:0",
    ] {
        assert!(parse(s).is_err(), "{s}");
    }
}
#[test]
fn playback_catches_skipped_frames_without_retriggering_and_preserves_order() {
    let mut p = project();
    let rows = vec![
        slide(&p.shows[0], 2, 2000),
        slide(&p.shows[0], 0, 0),
        slide(&p.shows[0], 1, 500),
        json!({"type":"action","time":500,"data":{"triggers":["clear_audio"]}}),
    ];
    Scope::Show
        .write(&mut p, 0, 0, json!({"actions":rows,"loop":true}))
        .unwrap();
    let mut plan = Plan::build(&p, 0, 0, Scope::Show).unwrap();
    assert!(plan.looping);
    assert_eq!(plan.visible(500, 1500), [(500, 2), (500, 3)]);
    assert_eq!(plan.visible(2000, 1), [(2000, 0)]);
    assert_eq!(plan.due(0), 0..1);
    assert_eq!(plan.due(0), 1..1);
    assert_eq!(plan.due(1600), 1..3);
    assert_eq!(plan.events[1].op, Operation::Slide(0, 1, 0));
    assert_eq!(
        plan.events[2].op,
        Operation::Command("clear_audio".into(), V::Null)
    );
    assert_eq!(plan.due(3000), 3..4);
    assert_eq!(plan.seek(499), [0]);
    assert!(plan.seek(500).is_empty());
    assert_eq!(plan.due(500), 1..3);
    assert_eq!(plan.due(500), 3..3);
    assert_eq!(plan.seek(800), [1]);
    assert_eq!(plan.due(2000), 3..4);
}
#[test]
fn project_events_expand_layout_timeline_and_survive_export() {
    let mut p = project();
    let show_key = p.shows[0].key.clone();
    let cue = slide(&p.shows[0], 1, 1000);
    Scope::Show
        .write(&mut p, 0, 0, json!({"actions":[cue],"custom":{"x":7}}))
        .unwrap();
    let raw = json!({"actions":[{"type":"show","time":1200,"data":{"id":show_key}}]});
    Scope::Project.write(&mut p, 0, 0, raw.clone()).unwrap();
    let plan = Plan::build(&p, 0, 0, Scope::Project).unwrap();
    assert_eq!(plan.events[0].time, 2200);
    assert_eq!(plan.events[0].op, Operation::Slide(0, 1, 0));
    let export: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    assert_eq!(export["project"]["timeline"], raw);
    let show = Show::parse(&String::from_utf8(p.shows[0].export().unwrap()).unwrap()).unwrap();
    assert_eq!(
        show.data["layouts"][show.layout()]["timeline"]["custom"]["x"],
        7
    );
}
#[test]
fn linked_reordered_slides_and_invalid_references() {
    let mut p = project();
    let mut row = slide(&p.shows[0], 2, 0);
    row["data"]["index"] = json!(0);
    Scope::Show
        .write(&mut p, 0, 0, json!({"actions":[row]}))
        .unwrap();
    let plan = Plan::build(&p, 0, 0, Scope::Show).unwrap();
    assert_eq!(plan.events[0].op, Operation::Slide(0, 2, 0));
    for item in [
        json!({"type":"slide","time":2,"data":{"id":"missing","index":2}}),
        json!({"type":"show","time":0,"data":{"id":"invalid"}}),
        json!({"type":"audio","time":0,"data":{"path":"secret.wav"}}),
        json!({"type":"action","time":0,"data":{"triggers":["quit"]}}),
        json!({"type":"slide","time":-1,"data":{"index":0}}),
    ] {
        Scope::Show
            .write(&mut p, 0, 0, json!({"actions":[item]}))
            .unwrap();
        assert!(Plan::build(&p, 0, 0, Scope::Show).is_err());
    }
}
#[test]
fn media_seek_skips_completed_clips() {
    let mut p = project();
    p.audio.push("music.wav".into());
    let item = json!({"type":"audio","time":100,"duration":2.5,"data":{"path":"music.wav"}});
    Scope::Show
        .write(&mut p, 0, 0, json!({"actions":[item]}))
        .unwrap();
    let mut plan = Plan::build(&p, 0, 0, Scope::Show).unwrap();
    assert_eq!(plan.end, 2600);
    assert_eq!(plan.seek(1200), [0]);
    assert!(plan.seek(2600).is_empty());
}
#[test]
fn bezier_keyframes_do_not_mutate_the_original_slide() {
    let p = project();
    let mut current = p.shows[0].cues[0].clone();
    let base = current.layers[0].bounds;
    let frame =
        |ms, x| json!({"type":"style","time":ms,"data":{"key":"left","indexes":[0],"value":x}});
    let track = Styles::build(&[frame(1000, 500), frame(0, 100)]).unwrap();
    for (t, x) in [(0, 100.), (500, 300.), (1000, 500.), (1200, 500.)] {
        track.apply(&mut current, t);
        assert!((current.layers[0].bounds[0] - x).abs() < 0.01);
    }
    assert_eq!(p.shows[0].cues[0].layers[0].bounds, base);
    let mut invalid = frame(0, 0);
    invalid["data"]["key"] = json!("script");
    assert!(Styles::build(&[invalid]).is_err());
}

impl crate::Desk {
    pub(crate) fn timeline_check(&mut self, w: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        use super::Button;
        use crate::Cmd::*;
        assert!(crate::operator::DATA.get().is_some());
        self.handle(Page("Timeline"), w, cx);
        self.timecode_check(w, cx);
        self.handle(Take(0), w, cx);
        self.timeline_button(Button::Record, w, cx).unwrap();
        assert!(
            self.api_request(&json!({"action":"stop_timeline"}), w, cx)
                .is_err()
        );
        assert!(self.timeline.recording);
        self.timeline.origin = Some((std::time::Instant::now(), 1000));
        self.handle(Take(1), w, cx);
        self.timeline_button(Button::Stop, w, cx).unwrap();
        let rows = actions(self.track());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["data"]["index"], 1);
        self.timeline_button(Button::Play, w, cx).unwrap();
        assert_eq!(self.selection.cue, 0);
        self.timeline_button(Button::Play, w, cx).unwrap();
        assert!(self.timeline.origin.is_none());
        self.timeline_button(Button::Play, w, cx).unwrap();
        self.timeline.origin = Some((std::time::Instant::now(), 2000));
        self.timeline_tick(w, cx).unwrap();
        assert_eq!(self.selection.cue, 1);
        assert!(self.timeline.origin.is_none());
        self.handle(Undo(false), w, cx);
        assert_eq!(actions(self.track()).len(), 0);
        self.timeline_button(Button::Fill, w, cx).unwrap();
        assert_eq!(actions(self.track()).len(), 4);
        let play = json!({"action":"start_timeline"});
        let pause = json!({"action":"pause_timeline"});
        let stop = json!({"action":"stop_timeline"});
        let seek = |s: f64| json!({"action":"set_timeline_time","seconds":s});
        self.handle(Page("Show"), w, cx);
        self.api_request(&play, w, cx).unwrap();
        assert_eq!(self.page, "Timeline");
        assert!(self.timeline.origin.is_some());
        let origin = self.timeline.origin;
        self.api_request(&play, w, cx).unwrap();
        assert_eq!(self.timeline.origin, origin);
        assert!(self.api_request(&seek(600.), w, cx).is_err());
        assert_eq!(self.timeline.origin, origin);
        self.api_request(&seek(5.), w, cx).unwrap();
        assert!(self.timeline.origin.is_some());
        assert_eq!(self.selection.cue, 1);
        self.api_request(&pause, w, cx).unwrap();
        self.api_request(&pause, w, cx).unwrap();
        assert!(self.timeline.origin.is_none());
        self.api_request(&seek(0.25), w, cx).unwrap();
        assert_eq!(self.timeline.pos, 250);
        assert_eq!(self.selection.cue, 1);
        self.api_request(&play, w, cx).unwrap();
        assert_eq!(self.selection.cue, 0);
        self.api_request(&stop, w, cx).unwrap();
        assert_eq!(self.timeline.pos, 0);
        assert!(self.timeline.origin.is_none() && self.timeline.plan.is_none());
        self.timeline_button(Button::Play, w, cx).unwrap();
        self.handle(Lock, w, cx);
        assert!(self.timeline.origin.is_none());
        assert!(self.timeline_button(Button::Play, w, cx).is_err());
        self.handle(Lock, w, cx);
        self.handle(Undo(false), w, cx);
        self.handle(Page("Show"), w, cx);
    }
}

#[test]
fn seek_does_not_restart_cleared_media_or_slides() {
    let mut p = project();
    p.audio.push("local.wav".into());
    let rows = vec![
        slide(&p.shows[0], 0, 0),
        json!({"type":"audio","time":1,"data":{"path":"local.wav"}}),
        json!({"type":"action","time":20,"data":{"triggers":["clear_all"]}}),
    ];
    Scope::Show
        .write(&mut p, 0, 0, json!({"actions":rows}))
        .unwrap();
    let mut plan = Plan::build(&p, 0, 0, Scope::Show).unwrap();
    assert_eq!(plan.seek(14), [0, 1]);
    assert!(plan.seek(26).is_empty());
}

#[test]
fn seek_resolves_three_tracks_once_even_at_a_cut_or_after_a_short_replacement() {
    use Operation::*;
    let mut plan = Plan::default();
    for (time, op, duration) in [
        (0, Slide(0, 0, 0), 0),
        (3, Audio(0), 0),
        (4, Video(0), 0),
        (5, Slide(0, 1, 0), 0),
        (5, Audio(1), 3),
        (7, Command("clear_background".into(), V::Null), 0),
        (10, Command("clear_all".into(), V::Null), 0),
        (11, Video(1), 0),
    ] {
        plan.events.push(Event { time, op, duration });
    }
    assert_eq!(plan.seek(5), [2]);
    assert_eq!(plan.due(5), 3..5);
    assert_eq!(plan.seek(6), [3, 4, 2]);
    assert_eq!(plan.seek(7), [3, 4]);
    assert_eq!(plan.seek(8), [3]);
    assert!(plan.seek(10).is_empty());
    assert_eq!(plan.seek(12), [7]);
    assert_eq!(plan.seek(4), [0, 1]);
}
