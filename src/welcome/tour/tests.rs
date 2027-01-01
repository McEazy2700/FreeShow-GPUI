use super::{Nav, STEPS, Step::*, Tour, Welcome, locale, pack, shade, target, valid};
use crate::welcome::{Act, Control, Form};

fn running() -> Welcome {
    Welcome(None, Some(Tour::default()))
}

#[test]
fn setup_opt_in_does_not_replace_enter_or_language_search() {
    let mut f = Form::new(true);
    assert!(matches!(
        f.key("enter", false),
        Some(Act::Press(Control::Start))
    ));
    assert!(matches!(
        f.key("g", false),
        Some(Act::Press(Control::Guide))
    ));
    for _ in 0..4 {
        f.key("tab", false);
    }
    assert!(matches!(
        f.key("enter", false),
        Some(Act::Press(Control::Guide))
    ));
    f.focus_language(0);
    assert!(f.key("g", false).is_none());
    assert!(f.picker.is_some());
    assert!(Form::new(false).key("g", false).is_none());
}

#[test]
fn forward_visits_all_upstream_topics_and_restores_underlying_page() {
    let mut w = running();
    for page in STEPS {
        assert!(w.active());
        assert_eq!(w.step(), Some(page));
        assert_eq!(w.guide_page("Help"), "Show");
        assert_eq!(
            w.guide_drawer("Audio"),
            if matches!(page, Drawer | Search | Categories) {
                "Shows"
            } else {
                ""
            }
        );
        assert_eq!(w.guide_projects(), matches!(page, Projects | ProjectAdd));
        assert_eq!(
            w.guide_menu("Edit"),
            if matches!(page, Paste) { "File" } else { "" }
        );
        w.navigate(Nav::Next);
    }
    assert!(!w.active());
    assert_eq!(w.guide_page("Help"), "Help");
    assert_eq!(w.guide_drawer("Audio"), "Audio");
    assert_eq!(w.guide_menu("Edit"), "Edit");
}

#[test]
fn backward_from_last_and_escape_and_interruption_leave_no_residual_state() {
    for k in ["right", "space", "enter"] {
        assert_eq!(Nav::key(k), Some(Nav::Next));
    }
    for k in ["delete", "c", "1", "l", "p", "up"] {
        assert_eq!(Nav::key(k), None);
    }
    let mut w = running();
    w.navigate(Nav::key("end").unwrap());
    assert_eq!(w.step(), Some(End));
    w.navigate(Nav::key("left").unwrap());
    assert_eq!(w.step(), Some(Edit));
    w.navigate(Nav::key("home").unwrap());
    assert_eq!(w.step(), Some(Intro));
    w.navigate(Nav::Back);
    assert!(!w.active());
    let mut w = running();
    w.navigate(Nav::Next);
    w.navigate(Nav::key("escape").unwrap());
    assert!(!w.active());
    let mut w = running();
    w.end_guide();
    w.navigate(Nav::Next);
    assert!(!w.active());
    let mut setup = Welcome(Some(Form::new(true)), None);
    setup.end_guide();
    assert!(setup.active());
}
#[test]
fn masks_leave_a_single_clear_region_on_small_and_custom_desks() {
    for (w, h, panes) in [
        (900., 580., [200., 200., 212.]),
        (1280., 770., [364., 410., 430.]),
        (1920., 1080., [480., 480., 740.]),
    ] {
        for step in STEPS {
            let area = target(step, w, h, panes);
            if !matches!(step, Intro | End) {
                assert!(valid(area, w, h), "{step:?}: {area:?}")
            }
            let mut covered = area[2] * area[3];
            for [x, y, width, height] in shade(area, w, h) {
                assert!(x >= 0. && y >= 0. && width >= 0. && height >= 0.);
                assert!(x + width <= w && y + height <= h);
                covered += width * height;
            }
            assert_eq!(covered, w * h, "{step:?}");
        }
    }
    assert!(!valid([1200., 700., 300., 300.], 1280., 770.));
    assert!(!valid([f32::NAN, 0., 300., 100.], 1280., 770.));
}

#[test]
fn all_languages_have_complete_native_tour_steps() {
    for (i, (code, _)) in locale::choices().iter().enumerate() {
        let lang = pack(i);
        assert!(!lang.skip.trim().is_empty());
        for index in 0..STEPS.len() {
            let tour = Tour {
                index,
                ..Default::default()
            };
            let body = tour.description(lang, code.starts_with("en"));
            assert!(!lang.titles[index].trim().is_empty());
            assert!(!body.trim().is_empty(), "{code} step {index}");
        }
    }
}

impl crate::Desk {
    /// Called with the native operator and two live synthetic outputs.
    pub(crate) fn exercise_guide(&mut self, w: &mut gpui::Window, cx: &mut gpui::Context<Self>) {
        use crate::Cmd::Page;
        use gpui::{KeyDownEvent, Keystroke};
        let key = |text: &str| KeyDownEvent {
            keystroke: Keystroke::parse(text).unwrap(),
            is_held: false,
        };
        let selection = |d: &crate::Desk| (d.selection.show, d.selection.cue);
        let live = |d: &crate::Desk| {
            let s = &d.screen;
            (
                s.position.clone(),
                s.current.as_ref().map(|c| c.text.clone()),
                s.hide_bg,
                s.hide_text,
                s.overlay.clone(),
                s.advance,
                s.timer,
                d.locked,
            )
        };
        assert!(self.screen.position.is_some());
        assert!(self.outputs.iter().flatten().count() >= 2);
        let (project, cue, screen, outputs) = (
            self.show().export().unwrap(),
            selection(self),
            live(self),
            self.outputs.clone(),
        );
        self.handle(Page("Help"), w, cx);
        assert_eq!(self.page, "Help", "{}", self.status);
        let drawer = self.drawer;
        self.begin_guide(w, cx);
        for step in STEPS {
            assert_eq!(self.welcome.step(), Some(step));
            self.guide_key(&key("delete"), w, cx);
            self.guide_key(&key("ctrl-o"), w, cx);
            self.guide_key(
                &KeyDownEvent {
                    is_held: true,
                    ..key("right")
                },
                w,
                cx,
            );
            assert_eq!(self.welcome.step(), Some(step));
            self.guide_key(&key("right"), w, cx);
            assert_eq!(live(self), screen);
            assert_eq!(selection(self), cue);
            assert_eq!(self.drawer, drawer);
            assert!(self.outputs == outputs);
        }
        assert!(!self.welcome.active());
        assert_eq!(self.page, "Help");
        self.begin_guide(w, cx);
        self.guide_key(&key("escape"), w, cx);
        assert!(!self.welcome.active());
        self.begin_guide(w, cx);
        self.handle(Page("Show"), w, cx);
        assert!(!self.welcome.active());
        assert_eq!(self.page, "Show");
        assert_eq!(live(self), screen);
        assert_eq!(self.show().export().unwrap(), project);
    }
}
