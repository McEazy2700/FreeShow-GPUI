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
        track.apply(&mut current, t, None);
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
        self.timeline_reveal_check(w, cx);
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
        let defaults = self.timeline.defaults;
        let speed = |value: f64| json!({"action":"change_slide_timeline_speed","value":value});
        self.api_request(
            &json!({"action":"change_transition","type":"scale","duration":1200}),
            w,
            cx,
        )
        .unwrap();
        self.api_request(
            &json!({"action":"change_transition","id":"media","type":"none"}),
            w,
            cx,
        )
        .unwrap();
        self.handle(Take(1), w, cx);
        self.handle(Take(0), w, cx);
        let change = self.screen.change.unwrap();
        assert_eq!((change.text.kind, change.media.kind), ("scale", "none"));
        self.timeline_button(Button::Scope(Scope::Slide), w, cx)
            .unwrap();
        self.save_track(keyframes(), true).unwrap();
        self.api_request(&speed(0.), w, cx).unwrap();
        self.handle(Take(0), w, cx);
        assert_eq!(
            self.screen.current.as_ref().unwrap().layers[0].bounds[0],
            100.
        );
        self.timeline_button(Button::Play, w, cx).unwrap();
        self.timeline_button(Button::Rate(200), w, cx).unwrap();
        let start = std::time::Instant::now();
        self.timeline.origin = Some((start, 100));
        assert_eq!(
            self.timeline
                .elapsed_at(start + std::time::Duration::from_millis(200)),
            500
        );
        self.api_request(&speed(0.), w, cx).unwrap();
        let paused = self.timeline.pos;
        assert_eq!(
            self.timeline
                .elapsed_at(start + std::time::Duration::from_secs(10)),
            paused
        );
        self.timeline_button(Button::Stop, w, cx).unwrap();
        self.handle(Lock, w, cx);
        assert!(self.api_request(&speed(2.), w, cx).is_err());
        self.handle(Lock, w, cx);
        self.handle(Undo(false), w, cx);
        self.timeline_button(Button::Scope(Scope::Show), w, cx)
            .unwrap();
        self.timeline.defaults = defaults;
        self.handle(Take(0), w, cx);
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

fn keyframes() -> V {
    json!({"actions":[
        {"type":"style","time":0,"data":{"key":"left","value":"100px"}},
        {"type":"style","time":1000,"data":{"indexes":[0],"key":"left","value":500}}
    ]})
}

#[test]
fn ordinary_take_runs_visual_keys_only_and_never_rewrites_the_source() {
    use super::{Live, Rate};
    use std::time::{Duration, Instant};
    let mut p = project();
    let mut raw = keyframes();
    raw["actions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"action","time":0,"data":{"triggers":["clear_all"]}}));
    Scope::Slide.write(&mut p, 0, 0, raw.clone()).unwrap();
    assert!(Plan::build(&p, 0, 0, Scope::Slide).is_err());
    let s = &p.shows[0];
    let mut screen = crate::Screen::default();
    let x = |v: &crate::Screen| v.current.as_ref().unwrap().layers[0].bounds[0];
    let base = s.cues[0].layers[0].bounds;
    screen.take(s, 0);
    assert_eq!(x(&screen), 100.);
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    screen.slide_animation = Live::new(&raw, Rate(1.), now);
    screen.change_slide_speed(Rate(2.), at(250));
    assert!(screen.slide_pulse(at(375)));
    assert!((x(&screen) - 300.).abs() < 0.01);
    screen.change_slide_speed(Rate(0.), at(375));
    assert!(!screen.slide_pulse(at(5000)) && !screen.slide_moving());
    screen.resolve(s.cues[0].clone(), None);
    assert!((x(&screen) - 300.).abs() < 0.01);
    screen.change_slide_speed(Rate(-1.), at(5000));
    assert!(screen.slide_pulse(at(5500)));
    assert_eq!(x(&screen), 100.);
    assert!(!screen.slide_moving());
    screen.change_slide_speed(Rate(1.), at(5500));
    screen.hold_slide(true);
    assert!(!screen.slide_pulse(at(60000)));
    assert_eq!(x(&screen), 100.);
    screen.take(s, 1);
    assert!(!screen.slide_moving());
    assert_eq!(s.cues[0].layers[0].bounds, base);
}

#[test]
fn playback_api_bounds_negative_loops_holds_and_defaults() {
    use super::{PlaybackStyle, Rate};
    use std::time::Duration;
    let speed =
        |v: V| PlaybackStyle::parse(&json!({"action":"change_slide_timeline_speed","value":v}));
    for bad in [
        json!(11),
        json!(-10.1),
        json!({}),
        json!("2.0"),
        json!(false),
    ] {
        assert!(speed(bad).is_err());
    }
    assert_eq!(speed(V::Null).unwrap(), PlaybackStyle::Speed(Rate(1.)));
    assert_eq!(
        Rate(-0.5).advance(100., Duration::from_millis(2500), 1000, true),
        850.
    );
    assert_eq!(
        Rate(2.).advance(100., Duration::from_millis(1400), 1000, true),
        900.
    );
    assert_eq!(Rate(0.).advance(101., Duration::MAX, 1000, true), 101.);
    for (key, value) in [
        ("id", json!("stage")),
        ("type", json!("external")),
        ("duration", json!(-1)),
        ("duration", json!(60001)),
        ("duration", json!("1")),
        ("delay", json!(null)),
        ("easing", json!("script")),
        ("fadeInOffset", json!(101)),
        ("custom", json!({"direction":"north"})),
    ] {
        assert!(PlaybackStyle::parse(&json!({"action":"change_transition",(key):value})).is_err());
    }
    let t = PlaybackStyle::parse(&json!({"action":"change_transition","id":"media"})).unwrap();
    let PlaybackStyle::Transition { media, value } = t else {
        panic!()
    };
    assert!(media);
    assert_eq!(
        (value.kind, value.duration, value.easing),
        ("fade", 500, "sine")
    );
}

#[test]
fn explicit_cut_defeats_session_override_without_mutating_current_take() {
    use super::Defaults;
    use crate::transition::Transition;
    let mut p = project();
    let s = Arc::make_mut(&mut p.shows[0]);
    s.order()[2]["transition"] = json!({"type":"none"});
    let mut screen = crate::Screen::default();
    let text = Transition::read(&json!({"type":"slide","duration":4000}), false);
    let media = Transition::read(&json!({"type":"crossfade","duration":2000}), true);
    let settings = Defaults {
        transitions: [Some(text), Some(media)],
        ..Default::default()
    };
    screen.take_styled(s, 0, settings);
    screen.take_styled(s, 1, settings);
    let first = screen.change.unwrap();
    assert_eq!((first.text, first.media), (text, media));
    screen.take_styled(s, 2, settings);
    assert_eq!(screen.change.unwrap().text.kind, "none");
    assert_eq!(screen.change.unwrap().media, media);
    assert_eq!(first.text, text);
    assert_eq!(s.transitions(&s.cues[1])[0].kind, "fade");
}

#[test]
fn static_slide_loops_idle_and_malformed_animation_stays_inert() {
    let mut p = project();
    let raw = json!({"loop":true,"actions":[
        {"type":"style","time":200,"data":{"key":"width","value":400}},
        {"type":"style","time":600,"duration":0.5,"data":{"key":"width","value":400}},
    ]});
    Scope::Slide.write(&mut p, 0, 0, raw).unwrap();
    let plan = Plan::build(&p, 0, 0, Scope::Slide).unwrap();
    assert_eq!(plan.end, 1100);
    let mut screen = crate::Screen::default();
    screen.take(&p.shows[0], 0);
    assert_eq!(screen.current.as_ref().unwrap().layers[0].bounds[2], 400.);
    assert!(!screen.slide_moving());
    for row in [
        json!({"type":"style","time":-1,"data":{"key":"width","value":33}}),
        json!({"type":"style","time":1,"data":{"key":"left","value":"NaN"}}),
        json!({"type":"style","time":1,"data":{"key":"top","indexes":[-1],"value":33}}),
        json!({"type":"style","time":MAX,"duration":0.01,"data":{"key":"top","value":33}}),
    ] {
        assert!(Styles::visual(&[row]).is_err());
    }
}

#[test]
fn mixed_font_keyframes_restore_ratios_after_the_minimum_size() {
    let mut p = project();
    let first = &mut Arc::make_mut(&mut p.shows[0]).cues[0];
    let layer = crate::show::Layer::read(
        0,
        &json!({"lines":[{"text":[{"value":"Big","style":"font-size:90px;"},{"value":"small","style":"font-size:27px;"}]}]}),
    );
    let original = format!("{:?}", layer.rich);
    let size = layer.size;
    Arc::make_mut(&mut Arc::make_mut(first).layers)[0] = layer;
    let frame =
        |time, value| json!({"type":"style","time":time,"data":{"key":"font-size","value":value}});
    Scope::Slide
        .write(
            &mut p,
            0,
            0,
            json!({"actions":[frame(0,1.),frame(1000,size)]}),
        )
        .unwrap();
    let mut screen = crate::Screen::default();
    screen.take(&p.shows[0], 0);
    assert_eq!(screen.current.as_ref().unwrap().layers[0].size, 1.);
    for t in [1000, 0, 1000] {
        screen.manual_slide_time(t);
    }
    let restored = &screen.current.as_ref().unwrap().layers[0];
    assert_eq!(restored.size, size);
    assert_eq!(format!("{:?}", restored.rich), original);
}

#[test]
fn free_show_waits_are_relative_local_offsets_and_colon_trigger_ids_are_distinct() {
    let mut p = project();
    let raw = json!({"actions":[
        {"type":"action","time":100,"data":{"triggers":["id_start_timer:0","wait:1","id_start_timer:1","wait:2","id_stop_timer"],"actionValues":{
            "id_start_timer:0":{"id":"a"},"id_start_timer:1":{"id":"b"},"id_stop_timer":{"id":"a"},
            "wait:1":{"number":0.75},"wait:2":{"number":1.5}}}},
        {"type":"action","time":500,"data":{"triggers":["clear_drawing"]}}
    ]});
    Scope::Show.write(&mut p, 0, 0, raw.clone()).unwrap();
    let mut plan = Plan::build(&p, 0, 0, Scope::Show).unwrap();
    assert_eq!(
        plan.events.iter().map(|e| e.time).collect::<Vec<_>>(),
        [100, 500, 850, 2350]
    );
    assert_eq!(
        plan.events[2].op,
        Operation::Command("id_start_timer".into(), json!({"id":"b"}))
    );
    assert_eq!(plan.due(849), 0..2);
    assert_eq!(plan.due(850), 2..3);
    assert_eq!(plan.due(851), 3..3);
    assert!(plan.seek(1000).is_empty());
    assert_eq!(plan.due(2400), 3..4);
    for invalid in [
        json!({"triggers":["wait","clear_all"],"actionValues":{"wait":{"number":86400}}}),
        json!({"triggers":["wait"],"actionValues":{"wait":{"number":-1}}}),
        json!({"triggers":["id_start_timer"]}),
        json!({"triggers":["open_file:1"]}),
        json!({"triggers":["clear_slide"],"conditions":{"clear_slide":{"test":false}}}),
        json!({"triggers":["next_slide"],"actionValues":{"next_slide":{"outputId":"other"}}}),
    ] {
        let mut bad = raw.clone();
        bad["actions"][0]["data"] = invalid;
        Scope::Show.write(&mut p, 0, 0, bad).unwrap();
        assert!(Plan::build(&p, 0, 0, Scope::Show).is_err());
    }
}

#[test]
fn overlay_actions_bind_stable_keys_and_reject_missing_references() {
    let mut p = project();
    p.overlays = vec!["Zulu".into(), "Alpha".into()];
    let alpha = p.overlays[1].key.clone();
    let data = json!({"triggers":["index_select_overlay","name_select_overlay","id_select_overlay","clear_overlay"],"actionValues":{
        "index_select_overlay":{"index":0},"name_select_overlay":{"value":"Alpha"},
        "id_select_overlay":{"id":alpha,"value":true},"clear_overlay":{"id":alpha}}});
    let raw = json!({"actions":[{"time":12,"type":"action","data":data}]});
    Scope::Project.write(&mut p, 0, 0, raw).unwrap();
    let plan = Plan::build(&p, 0, 0, Scope::Project).unwrap();
    for (i, event) in plan.events.iter().enumerate() {
        let Operation::Command(_, args) = &event.op else {
            panic!()
        };
        assert_eq!(args["id"], alpha);
        assert_eq!(
            args["value"].as_bool(),
            [None, None, Some(true), Some(false)][i]
        );
    }
    p.overlays.pop();
    assert!(Plan::build(&p, 0, 0, Scope::Project).is_err());
}

#[test]
fn opacity_rotation_group_and_curve_interpolation_preserve_source_and_extension_data() {
    use super::{curve::Segment, edit};
    let mut show = Show::new("Motion", &[("A", "Layer")]);
    let id = show.cues[0].id.clone();
    let mut layer = crate::show::make_item("Second");
    layer["style"] = json!("left:20px;top:40px;opacity:0.8;background-color:#cc4499;rotate:25deg;");
    show.data["slides"][&id]["items"]
        .as_array_mut()
        .unwrap()
        .push(layer);
    show.compile().unwrap();
    let cue = &show.cues[0];
    let amount = |key, items, s, time| edit::keyframe(cue, key, items, s, time).unwrap();
    let mut rows = vec![
        amount("rotate", "1,2", "0deg", 0),
        amount("opacity", "2,1", "0%", 0),
        amount("rotate", "1,2", "180", 1000),
        amount("opacity", "1,2", "100%", 1000),
    ];
    rows[0]["easing"] = json!({"x1":0.73,"extension":42});
    rows[2]["easing"] = json!({"y2":-1.2});
    let mut seg = Segment::new(&rows, 2).unwrap();
    assert_eq!(seg.points, [0.42, 0., 0.58, 1.]);
    seg.set(0, -8., 1.7);
    seg.set(1, 8., 9.);
    assert_eq!(seg.points, [0., 1.7, 1., 2.]);
    seg.apply(&mut rows).unwrap();
    assert_eq!(rows[0]["easing"]["extension"], 42);
    assert_eq!(rows[0]["easing"]["x1"], 0.73);
    assert_eq!(rows[2]["easing"]["y2"], -1.2);
    let mut current = cue.clone();
    Styles::build(&rows)
        .unwrap()
        .apply(&mut current, 500, Some(cue));
    assert!(current.layers[0].rotation.unwrap().degrees() > 180.);
    seg.points = [0.5; 4];
    seg.apply(&mut rows).unwrap();
    let track = Styles::build(&rows).unwrap();
    for t in [1000, 0, 500] {
        track.apply(&mut current, t, Some(cue));
    }
    for l in current.layers.iter() {
        assert_eq!(l.rotation.unwrap().degrees(), 90.);
        assert!((l.panel.as_ref().unwrap().opacity - 0.5).abs() < 0.001);
    }
    assert_eq!(cue.layers[1].rotation.unwrap().degrees(), 25.);
    assert_eq!(cue.layers[1].panel.as_ref().unwrap().opacity, 0.8);
    assert!(current.layers[1].panel.as_ref().unwrap().fill.is_some());
    let original_id = rows[2]["id"].clone();
    edit::insert(&mut rows, amount("rotate", "2,1", "360", 1000)).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[2]["id"], original_id);
    assert_eq!(rows[2]["easing"]["y2"], -1.2);
    assert_eq!(rows[2]["data"]["value"], 360.);
    for bad in ["", "0", "1,1", "2,3", "3", "-1", "1,"] {
        assert!(edit::keyframe(cue, "rotate", bad, "0", 0).is_err());
    }
    assert!(edit::amount("rotate", "20px").is_err());
    assert!(edit::amount("opacity", "101%").is_err());
    assert!(edit::amount("width", "NaN").is_err());
    assert_eq!(edit::amount("height", "50%").unwrap(), 540.);
}

#[test]
fn timeline_edits_obey_locked_repeats_locked_layers_and_project_locks() {
    let mut p = project();
    let frame = super::edit::keyframe(&p.shows[0].cues[0], "top", "1", "200", 500).unwrap();
    let raw = json!({"actions":[frame]});
    let s = Arc::make_mut(&mut p.shows[0]);
    let id = s.cues[0].id.clone();
    s.data["slides"][&id]["items"][0]["locked"] = json!(true);
    assert!(Scope::Slide.write(&mut p, 0, 0, raw.clone()).is_err());
    let s = Arc::make_mut(&mut p.shows[0]);
    s.data["slides"][&id]["items"][0]["locked"] = json!(false);
    s.order().push(json!({"id":id,"readOnly":true}));
    s.compile().unwrap();
    assert!(Scope::Slide.write(&mut p, 0, 0, raw.clone()).is_err());
    p.interchange_data = Some(Arc::new(json!({"manifest":{"project":{"locked":true}}})));
    for scope in [Scope::Show, Scope::Project, Scope::Slide] {
        assert!(scope.write(&mut p, 0, 0, raw.clone()).is_err());
    }
}

#[test]
fn authored_slide_reveals_and_clip_lengths_use_upstream_units() {
    let mut show = Show::new("Line test", &[("A", "First\nSecond")]);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["items"][0]["lineReveal"] = json!(true);
    show.compile().unwrap();
    let event = super::edit::slide_event(&show, "1:2", 125).unwrap();
    assert_eq!(event["data"]["line"], 2);
    assert_eq!(event["data"]["index"], 0);
    assert!(super::edit::slide_event(&show, "1:3", 125).is_err());
    let mut clip = json!({"time":123,"type":"video","data":{"path":"local-example.mp4"}});
    super::edit::clip_duration(&mut clip, 1510).unwrap();
    assert_eq!(clip["duration"], 1.51);
    assert!(super::edit::clip_duration(&mut clip, MAX).is_err());
    super::edit::clip_duration(&mut clip, 0).unwrap();
    assert!(clip.get("duration").is_none());
    assert_eq!(clip["data"]["path"], "local-example.mp4");
}

#[test]
fn reverse_take_amends_only_the_recorded_event_at_a_shared_timestamp() {
    let p = project();
    let old = slide(&p.shows[0], 0, 500);
    let current = slide(&p.shows[0], 0, 500);
    let next = slide(&p.shows[0], 2, 600);
    let id = current["id"].as_str().unwrap().to_owned();
    let mut rows = vec![old.clone(), current, next.clone()];
    super::edit::set_recorded_line(&mut rows, &id, 2).unwrap();
    assert_eq!(rows[0], old);
    assert_eq!(rows[1]["data"]["line"], 2);
    assert_eq!(rows[1]["time"], 500);
    assert_eq!(rows[2], next);
    assert!(super::edit::set_recorded_line(&mut rows, "missing", 3).is_err());
}

impl crate::Desk {
    fn timeline_reveal_check(&mut self, w: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        use super::Button;
        use crate::Cmd::*;
        use std::time::Instant;
        let saved = self.selection.clone();
        let undo = std::mem::take(&mut self.undo);
        let redo = std::mem::take(&mut self.redo);
        let mut doc = Show::new("Lines", &[("A", "One\nTwo"), ("B", "Next")]);
        doc.key = self.show().key.clone();
        let key = doc.cues[0].id.clone();
        doc.data["slides"][&key]["items"][0]["lineReveal"] = json!(true);
        doc.compile().unwrap();
        self.selection.cue = 0;
        self.selection.project.shows[self.selection.show] = Arc::new(doc);
        self.changed(w, cx);
        self.handle(Take(0), w, cx);
        self.timeline_button(Button::Record, w, cx).unwrap();
        for (ms, delta) in [
            (1000, 1),
            (2000, -1),
            (3000, 1),
            (4000, 1),
            (5000, 1),
            (6000, -1),
        ] {
            self.timeline.origin = Some((Instant::now(), ms));
            self.timeline_button(Button::Step(delta), w, cx).unwrap();
        }
        self.timeline_button(Button::Stop, w, cx).unwrap();
        let takes: Vec<_> = actions(self.track())
            .iter()
            .map(|r| {
                (
                    r["data"]["index"].as_u64().unwrap(),
                    r["data"]["line"].as_u64().unwrap_or(0),
                )
            })
            .collect();
        assert_eq!(
            takes,
            [(0, 0), (0, 1), (0, 0), (0, 1), (0, 2), (1, 0), (0, 2)]
        );
        self.timeline_button(Button::Play, w, cx).unwrap();
        for (ms, text) in [
            (1500, "One"),
            (2500, ""),
            (4500, "One\nTwo"),
            (5500, "Next"),
            (6500, "One\nTwo"),
        ] {
            self.timeline.origin = Some((Instant::now(), ms));
            self.timeline_tick(w, cx).unwrap();
            assert_eq!(self.screen.current.as_ref().unwrap().text, text);
        }
        self.handle(Undo(false), w, cx);
        assert!(actions(self.track()).is_empty());
        self.selection = saved;
        self.undo = undo;
        self.redo = redo;
        self.changed(w, cx);
    }
}
