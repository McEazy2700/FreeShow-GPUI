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
