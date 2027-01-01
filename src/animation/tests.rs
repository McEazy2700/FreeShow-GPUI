use super::*;
use crate::{Screen, Show, json, timing::Timing};

fn cut() -> Transition {
    Transition::read(&json!({"type":"none"}), false)
}

#[test]
fn item_phases_override_without_inheriting_the_wrong_direction() {
    let item = Timing::read(&json!({"transition":{
        "type":"fade","duration":240,
        "in":{"type":"slide","duration":300,"custom":{"direction":"bottom_top"}},
        "out":{"type":"scale","duration":800},
        "between":{"type":"blur","duration":400}
    }}));
    assert_eq!(item.end(cut(), true, false), 300);
    assert_eq!(item.end(cut(), false, false), 800);
    let incoming = item.pose(cut(), 150, true, false).unwrap();
    assert!((incoming.top - 0.5).abs() < 0.0001);
    assert!((item.pose(cut(), 400, false, false).unwrap().scale - 0.5).abs() < 0.0001);
    for enter in [false, true] {
        assert_eq!(item.end(cut(), enter, true), 400);
        assert!((item.pose(cut(), 200, enter, true).unwrap().blur - 2.5).abs() < 0.0001);
    }
    let edge = Timing::read(&json!({"transition":{"in":{"type":"slide","duration":220}}}));
    assert_eq!(edge.end(cut(), true, false), 220);
    assert_eq!(edge.end(cut(), false, false), 0);
    assert_eq!(edge.end(cut(), false, true), 0);
}

#[test]
fn spin_and_fly_are_distinct_from_an_opaque_slide() {
    let sample = |kind: &str| {
        Transition::read(
            &json!({"type":kind,"duration":600,"easing":"linear","fadeInOffset":0}),
            false,
        )
        .poses(300)
        .1
        .unwrap()
    };
    assert_eq!(sample("spin").rotation, 180.);
    assert_eq!(sample("spin").opacity, 0.5);
    assert_eq!(sample("fly").left, -0.5);
    assert_eq!(sample("fly").opacity, 0.5);
    assert_eq!(sample("slide").opacity, 1.);
    assert_eq!(samples(Pose::REST, 1.).count(), 1);
}
#[test]
fn blur_kernel_preserves_composited_opacity() {
    let pose = Pose {
        opacity: 0.67,
        blur: 3.,
        ..Pose::REST
    };
    let taps = samples(pose, 1.).collect::<Vec<_>>();
    assert_eq!(taps.len(), 9);
    let transparency = taps
        .iter()
        .fold(1., |a, (_, _, opacity)| a * (1. - opacity));
    assert!((1. - transparency - pose.opacity).abs() < 0.0001);
}

#[test]
fn scrolling_is_bounded_continuous_and_reversible() {
    let left = Marquee::read(&json!({"type":"right_left","speed":8,"gap":0})).unwrap();
    let right = Marquee {
        direction: "left_right",
        ..left
    };
    let positions = |s: Marquee, t: f64| s.positions(200., 100., t, 1.).collect::<Vec<_>>();
    assert_eq!(positions(left, 0.), vec![0., 100.]);
    assert_eq!(positions(left, 0.75), vec![-25., 75., 175.]);
    assert_eq!(positions(right, 0.75), vec![-75., 25., 125.]);
    assert_eq!(positions(left, 3.), positions(left, 0.));
    assert_eq!(positions(left, 3e9), positions(left, 0.));
    let bad = Marquee::read(&json!({"type":"top_bottom","speed":0,"gap":-999999})).unwrap();
    assert_eq!(bad.seconds, 1.);
    assert_eq!(bad.gap, -100.);
    assert!(bad.positions(8000., 5., 0.5, 1.).count() <= 58);
    assert!(Marquee::read(&json!({"type":"wild"})).is_none());
}

#[test]
fn editing_only_one_phase_preserves_unknown_keys_and_unrelated_actions() {
    let mut raw = json!({"actions":{"showTimer":0.15,"future":1,"transition":{"type":"scale","out":{"duration":99,"type":"slide","custom":{"direction":"top_bottom","legacy":true}},"in":{"type":"fade","misc":124}}},"scrolling":{"type":"right_left","future":5}});
    let mut draft = Draft::new(&raw);
    draft.command(Action::Phase(1), cut());
    assert!(!draft.changed());
    draft.command(Action::Duration(100), cut());
    draft.command(Action::Gap(10), cut());
    draft.write(&mut raw).unwrap();
    assert_eq!(raw["actions"]["transition"]["out"]["duration"], 199);
    assert_eq!(
        raw["actions"]["transition"]["out"]["custom"]["legacy"],
        true
    );
    assert_eq!(raw["actions"]["transition"]["in"]["misc"], 124);
    assert_eq!(raw["scrolling"]["future"], 5);
    draft.command(Action::Inherit, cut());
    draft.write(&mut raw).unwrap();
    assert!(raw["actions"]["transition"].is_null());
    assert_eq!(raw["actions"]["future"], 1);
    assert_eq!(raw["actions"]["showTimer"], 0.15);
}
#[test]
fn manual_clear_uses_out_and_a_new_take_cancels_the_exit() {
    let mut show = Show::new("Example", &[("One", "A"), ("Two", "B")]);
    let id = show.cues[0].id.clone();
    show.data["slides"][&id]["items"][0]["actions"] =
        json!({"hideTimer":2,"transition":{"out":{"type":"blur","duration":350}}});
    show.compile().unwrap();
    let mut screen = Screen::default();
    screen.take(&show, 0);
    screen.toggle_text();
    assert!(screen.hide_text);
    let visibility = screen.item_visibility.unwrap();
    assert!(!visibility.enter);
    assert_eq!(visibility.change.item_end, 2350);
    screen.take(&show, 1);
    assert!(screen.item_visibility.is_none() && !screen.hide_text);
}

impl crate::Desk {
    pub fn exercise_animation(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::Cmd::{Animate as A, Apply, Clear, New, Page, Take};
        match step {
            0 => {
                self.handle(New, w, cx);
                self.handle(Page("Edit"), w, cx);
                self.editor
                    .body
                    .update(cx, |f, cx| f.set_value("Native animation", w, cx));
                self.handle(A(Action::Toggle), w, cx);
                self.handle(A(Action::Phase(1)), w, cx);
                self.handle(A(Action::Duration(200)), w, cx);
            }
            1 => {
                self.handle(A(Action::Scroll), w, cx);
                self.handle(A(Action::Speed(-1)), w, cx);
                self.handle(A(Action::Gap(-10)), w, cx);
            }
            2 => {
                self.handle(Apply, w, cx);
                let l = &self.cue().layers[0];
                assert_eq!(l.scrolling.unwrap().seconds, 29., "{}", self.status);
                assert_eq!(l.scrolling.unwrap().gap, 90.);
                assert!(l.timing.as_ref().unwrap().custom.unwrap().parts[1].is_some());
                // Select a non-text item while the text editor still targets
                // layer zero. A single Apply must edit only the clock.
                self.handle(crate::Cmd::Widget("digital"), w, cx);
                let clock = self.cue().layers.last().unwrap().item;
                assert_ne!(clock, self.editor.style.item);
                self.editor.position.ids.insert(clock);
                let before = self.show().data["slides"][&self.cue().id]["items"].clone();
                for action in [
                    Action::Toggle,
                    Action::Phase(0),
                    Action::Kind("scale"),
                    Action::Wait(0, 300),
                ] {
                    self.handle(A(action), w, cx);
                }
                self.handle(Apply, w, cx);
                let items = &self.show().data["slides"][&self.cue().id]["items"];
                assert_eq!(items[0], before[0]);
                assert_eq!(
                    items[clock]["actions"]["transition"]["in"]["type"], "scale",
                    "{}",
                    self.status
                );
                assert_eq!(items[clock]["actions"]["showTimer"], 0.3);
                self.handle(crate::Cmd::Undo(false), w, cx);
                assert_eq!(self.show().data["slides"][&self.cue().id]["items"], before);
                self.handle(Page("Show"), w, cx);
                self.handle(Take(0), w, cx);
            }
            3 => {
                self.handle(Clear("Text"), w, cx);
                assert!(self.screen.hide_text);
                assert!(self.screen.item_visibility.is_some(), "{}", self.status);
            }
            4 => {
                self.handle(Clear("Text"), w, cx);
                assert!(!self.screen.hide_text);
                self.handle(Clear("All"), w, cx);
                assert!(self.screen.item_visibility.is_none() && self.screen.current.is_none());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn reset_preserves_items_with_no_animation_and_rejects_bad_shapes() {
    let mut item = json!({"lines":[]});
    let mut draft = Draft::new(&item);
    draft.command(Action::Inherit, cut());
    draft.write(&mut item).unwrap();
    assert_eq!(item, json!({"lines":[]}));
    draft.command(Action::Scroll, cut());
    assert!(draft.write(&mut json!({"scrolling":"corrupt"})).is_err());
    assert!(draft.write(&mut json!(3)).is_err());
}

#[test]
fn authored_base_is_shared_until_a_phase_is_overridden_and_reset() {
    let mut raw = json!({"actions":{"future":1,"transition":{"version":4}}});
    let mut draft = Draft::new(&raw);
    draft.command(Action::Kind("slide"), cut());
    draft.command(Action::Duration(200), cut());
    draft.command(Action::Phase(1), cut());
    draft.command(Action::Kind("scale"), cut());
    draft.command(Action::Phase(2), cut());
    draft.command(Action::Kind("blur"), cut());
    draft.write(&mut raw).unwrap();
    let phases = Phases::read(&raw["actions"]["transition"]).unwrap();
    assert_eq!(phases.choose(true, false).unwrap().kind, "slide");
    assert_eq!(phases.choose(false, false).unwrap().kind, "scale");
    for enter in [true, false] {
        assert_eq!(phases.choose(enter, true).unwrap().kind, "blur");
    }
    let mut next = Draft::new(&raw);
    next.command(Action::Phase(1), cut());
    next.command(Action::Follow, cut());
    next.write(&mut raw).unwrap();
    let transition = &raw["actions"]["transition"];
    assert_eq!(raw["actions"]["future"], 1);
    assert_eq!(transition["version"], 4);
    assert_eq!(transition["duration"], 700);
    assert!(transition.get("out").is_none());
    assert_eq!(transition["between"]["type"], "blur");
    assert_eq!(
        Phases::read(transition)
            .unwrap()
            .choose(false, false)
            .unwrap()
            .kind,
        "slide"
    );
}

#[test]
fn exit_direction_control_matches_the_motion_on_screen() {
    let mut raw = json!({"actions":{"transition":{"out":{"type":"slide","duration":500,"custom":{"direction":"left_right"}}}}});
    let mut draft = Draft::new(&raw);
    draft.command(Action::Phase(1), cut());
    for expected in ["right_left", "bottom_top", "top_bottom", "left_right"] {
        draft.write(&mut raw).unwrap();
        let t = Timing::read(&raw["actions"]);
        let exit = t.custom.unwrap().parts[1].unwrap();
        assert_eq!(editor::direction(exit.direction, 1), expected);
        let p = t.pose(cut(), 250, false, false).unwrap();
        assert!(match expected {
            "right_left" => p.left < 0.,
            "bottom_top" => p.top < 0.,
            "top_bottom" => p.top > 0.,
            _ => p.left > 0.,
        });
        draft.command(Action::Direction, cut());
    }
}

#[test]
fn selected_media_only_slide_roundtrips_with_timing_and_no_blank_text() {
    let mut show = Show::new("Layer test", &[("Intro", "")]);
    let id = show.cues[0].id.clone();
    let mut items = json!([
        {"type":"clock","clock":{"type":"digital","seconds":true,"dateFormat":"none","showTime":true},"actions":{"showTimer":0.25,"transition":{"type":"fade","duration":290,"extension":"A"}}},
        {"type":"media","src":"local-placeholder.png","actions":{"transition":{"type":"slide","duration":820,"extension":"B"}}},
        {"hidden":true,"type":"future","locked":true}
    ]);
    let untouched = items[2].clone();
    let mut draft = Draft::new(&Value::Null);
    for action in [
        Action::Kind("scale"),
        Action::Duration(100),
        Action::Wait(0, 100),
        Action::Wait(1, 500),
    ] {
        draft.selected(3, 0..2, &items, action, cut()).unwrap();
    }
    assert!(draft.group_changed() && !draft.changed());
    draft.write_groups(&mut items).unwrap();
    assert_eq!(items[2], untouched);
    assert_eq!(items[0]["actions"]["transition"]["extension"], "A");
    assert_eq!(items[1]["actions"]["transition"]["extension"], "B");
    show.data["slides"][&id]["items"] = items;
    show.compile().unwrap();
    let saved = Show::parse(&String::from_utf8(show.export().unwrap()).unwrap()).unwrap();
    assert_eq!(
        saved.data["slides"][&id]["items"].as_array().unwrap().len(),
        3
    );
    let layers = &saved.cues[0].layers;
    assert_eq!(layers.len(), 2);
    for (layer, start, duration) in [(&layers[0], 350, 390), (&layers[1], 100, 920)] {
        let timing = layer.timing.as_ref().unwrap();
        assert_eq!(timing.delays, [start, 500]);
        assert_eq!(timing.end(cut(), true, false), start + duration);
        assert_eq!(timing.pose(cut(), start - 1, true, false), None);
        assert_eq!(timing.pose(cut(), 499, false, false), Some(Pose::REST));
        assert_eq!(timing.end(cut(), false, false), 500 + duration);
    }
}

#[test]
fn failed_group_edit_or_commit_cannot_partially_update_an_earlier_member() {
    let mut items = json!([{"actions":{"extension":1}},{"readOnly":true}]);
    let mut d = Draft::new(&items[0]);
    for bad in [1, 2, usize::MAX] {
        assert!(
            d.selected(
                0,
                [0, bad].into_iter(),
                &items,
                Action::Duration(100),
                cut()
            )
            .is_err()
        );
        assert!(!d.changed() && !d.group_changed());
    }
    items[1] = json!({});
    d.selected(2, 0..2, &items, Action::Kind("blur"), cut())
        .unwrap();
    for invalid in [
        json!({"locked":true}),
        json!({"actions":[]}),
        json!({"actions":{"transition":"bad"}}),
        Value::Null,
    ] {
        items[1] = invalid;
        let before = items.clone();
        assert!(d.write_groups(&mut items).is_err());
        assert_eq!(items, before);
    }
}

#[test]
fn preview_uses_unsaved_delay_with_independent_wait_cap() {
    let raw = json!({"actions":{"showTimer":900,"hideTimer":0.5,"transition":{"type":"slide","duration":500,"out":{"type":"none"},"in":{"type":"blur"}}}});
    let draft = Draft::new(&raw);
    let settings = draft.settings(0, 0, &raw);
    let intro = view::preview_timing(settings, 0, cut(), [50000, 330]);
    assert_eq!(intro.pose(cut(), 4999, true, false), None);
    assert!(intro.pose(cut(), 5250, true, false).unwrap().blur > 0.);
    let base = view::preview_timing(settings, editor::BASE, cut(), [100, 330]);
    assert!(base.pose(cut(), 350, true, false).unwrap().left < 0.);
    let out = view::preview_timing(settings, 1, cut(), [100, 330]);
    assert_eq!(out.pose(cut(), 329, false, false), Some(Pose::REST));
    assert_eq!(out.pose(cut(), 330, false, false), None);
    assert_eq!(settings.delays, [900_000, 500]);
}

#[test]
fn spin_composes_static_rotation_and_extends_the_text_panel_bounds() {
    let mut raw = crate::show::make_item("Spin");
    raw["style"] = json!("width:500px;height:120px;background-color:#ffcc00;");
    let l = crate::Layer::read(0, &raw);
    assert!(turn(&l, 0.).is_none());
    let (r, _) = turn(&l, 90.).unwrap();
    assert_eq!(
        r.bounds([0., 0., 500., 120.], 1.),
        [190., -190., 120., 500.]
    );
    raw["style"] = json!("rotate:45deg;width:500px;height:120px;");
    let l = crate::Layer::read(0, &raw);
    let (r, extra) = turn(&l, 315.).unwrap();
    assert_eq!(r.degrees(), 0.);
    assert_eq!(r.degrees() + extra, 360.);
    assert_eq!(turn(&l, 45.).unwrap().0.degrees(), 90.);
    let still = crate::Layer::read(0, &json!({"type":"media","src":"placeholder.png"}));
    assert!(turn(&still, 90.).is_none());
}

#[test]
fn expire_simultaneous_items_once_and_leave_the_show_and_snapshot_intact() {
    use std::time::Duration;
    let mut show = Show::new("Auto hide", &[("Cue", "Original"), ("Next", "Follow")]);
    let id = show.cues[0].id.clone();
    let mut items = Vec::new();
    for (label, time) in [("A", 0.125), ("B", 2.), ("C", 0.125), ("D", 0.)] {
        let mut item = crate::show::make_item(label);
        item["actions"]["displayDuration"] = json!(time);
        items.push(item);
    }
    show.data["slides"][&id]["items"] = json!(items);
    show.compile().unwrap();
    let mut screen = Screen::default();
    screen.take(&show, 0);
    let start = Instant::now();
    screen.sync_durations(true, start);
    let at = |ms| start + Duration::from_millis(ms);
    let snapshot = screen.clone();
    assert!(!screen.expire_items(at(124)));
    assert!(screen.expire_items(at(125)));
    assert_eq!(screen.current.as_ref().unwrap().text, "B\nD");
    assert_eq!(snapshot.current.as_ref().unwrap().text, "A\nB\nC\nD");
    assert!(!screen.expire_items(at(1999)));
    assert!(screen.expire_items(at(2000)));
    assert_eq!(screen.current.as_ref().unwrap().text, "D");
    assert!(!screen.expire_items(at(5000)));
    assert_eq!(show.cues[0].text, "A\nB\nC\nD");
    screen.take(&show, 1);
    assert!(!screen.expire_items(at(1_000_000)));
    assert_eq!(screen.current.as_ref().unwrap().text, "Follow");
}

#[test]
fn dynamic_refresh_does_not_resurrect_expired_click_reveals() {
    use std::time::Duration;
    let mut show = Show::new("Reveal", &[("Cue", "Hint")]);
    let id = show.cues[0].id.clone();
    let item = &mut show.data["slides"][&id]["items"][0];
    item["actions"]["displayDuration"] = json!(0.5);
    item["clickReveal"] = json!(true);
    show.compile().unwrap();
    let mut screen = Screen::default();
    screen.take(&show, 0);
    assert!(screen.expiry.is_none());
    assert!(screen.step_reveal(1));
    assert_eq!(screen.current.as_ref().unwrap().text, "Hint");
    let earlier = Instant::now() - Duration::from_secs(2);
    screen.sync_durations(true, earlier);
    assert!(screen.pulse());
    assert_eq!(screen.current.as_ref().unwrap().text, "");
    screen.resolve(show.cues[0].clone(), None);
    assert_eq!(screen.current.as_ref().unwrap().text, "");
    assert!(screen.step_reveal(-1));
    assert!(screen.expiry.is_none());
    assert!(screen.step_reveal(1));
    assert_eq!(screen.current.as_ref().unwrap().text, "Hint");
    assert!(screen.expiry.is_some());
}

#[test]
fn display_duration_is_bounded_and_can_be_removed_without_erasing_waits() {
    let mut raw =
        json!({"actions":{"showTimer":"0.5","hideTimer":2,"displayDuration":3,"custom":true}});
    let mut draft = Draft::new(&raw);
    draft.command(Action::Display(-100), cut());
    draft.write(&mut raw).unwrap();
    let timing = Timing::read(&raw["actions"]);
    assert_eq!(timing.delays, [500, 2000]);
    assert_eq!(timing.display_ms, 2900);
    draft.command(Action::Display(i32::MAX), cut());
    draft.write(&mut raw).unwrap();
    assert_eq!(Timing::read(&raw["actions"]).display_ms, 86_400_000);
    draft.command(Action::Display(i32::MIN), cut());
    draft.write(&mut raw).unwrap();
    assert_eq!(
        raw["actions"],
        json!({"showTimer":"0.5","hideTimer":2,"custom":true})
    );
    for invalid in [
        json!(-1),
        json!("NaN"),
        json!("1e9999"),
        json!(true),
        Value::Null,
    ] {
        assert_eq!(
            Timing::read(&json!({"displayDuration":invalid})).display_ms,
            0
        );
    }
}
