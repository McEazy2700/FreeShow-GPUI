use super::{Options, Scope, plan::Plan};
use crate::{Show, json};
use std::sync::Arc;
fn options(s: &Show) -> Options {
    Options {
        find: "café".into(),
        to: "🎵".into(),
        scope: Scope::Show,
        show: 0,
        slide: s.cues[0].id.clone(),
        exact: false,
        words: true,
        notes: false,
    }
}
#[test]
fn across_styles_reanchors_chords_and_retains_run_metadata() {
    let mut s = Show::new("Talk", &[("Verse", "")]);
    let k = s.cues[0].id.clone();
    s.data["slides"][&k]["items"][0]["lines"][0] = json!({
       "text":[{"value":"CAF","style":"color:red;"},{"value":"É 🌿 café","bold":true},{"value":" caféteria","x":7}],
       "chords":[{"pos":0,"key":"C"},{"pos":4,"key":"D"},{"pos":8,"key":"E"},{"pos":12,"key":"F"}],
       "unknown":true
    });
    let again = s.order()[0].clone();
    s.order().push(again);
    s.compile().unwrap();
    let p = Plan::make(vec![Arc::new(s.clone())], options(&s)).unwrap();
    assert_eq!(p.count, 2);
    assert_eq!(p.outputs.len(), 1);
    let new = &p.outputs[0].1;
    assert_eq!(new.cues[1].text, "🎵 🌿 🎵 caféteria");
    let line = &new.data["slides"][&k]["items"][0]["lines"][0];
    assert_eq!(line["text"][0]["style"], "color:red;");
    assert_eq!(line["text"][1]["bold"], true);
    assert_eq!(line["text"][2]["x"], 7);
    assert_eq!(line["unknown"], true);
    for (i, pos) in [0, 2, 6, 8].into_iter().enumerate() {
        assert_eq!(line["chords"][i]["pos"], pos);
    }
    assert_eq!(s.cues[0].text, "CAFÉ 🌿 café caféteria");
}
#[test]
fn notes_cells_and_locked_groups_require_correct_scope() {
    let mut s = Show::new("First", &[("A", "café"), ("B", "café"), ("C", "café")]);
    let keys = s.cues.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    s.data["slides"][&keys[0]]["notes"] = json!("Café");
    s.data["slides"][&keys[0]]["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"table","table":{"rows":[{"cells":[{"text":"café"}]}]}}));
    s.data["slides"][&keys[1]]["locked"] = json!(true);
    s.data["slides"][&keys[1]]["children"] = json!([keys[2]]);
    let b = Show::new("Second", &[("A", "café")]);
    let input = vec![Arc::new(s.clone()), Arc::new(b)];
    let mut o = options(&s);
    o.exact = true;
    o.notes = true;
    o.to.clear();
    let plan = Plan::make(input.clone(), o.clone()).unwrap();
    assert_eq!(plan.count, 2);
    assert_eq!(plan.skipped, 2);
    assert_eq!(plan.outputs[0].1.data["slides"][&keys[0]]["notes"], "Café");
    o.exact = false;
    o.scope = Scope::Project;
    let p = Plan::make(input.clone(), o.clone()).unwrap();
    assert_eq!(p.count, 4);
    assert!(p.valid(&input, &o));
    assert!(!p.valid(&[input[1].clone(), input[0].clone()], &o));
    o.notes = false;
    assert!(!p.valid(&input, &o));
    o.scope = Scope::Slide;
    o.slide = keys[2].clone();
    assert_eq!(Plan::make(input, o).unwrap().count, 0);
}
#[test]
fn partial_unicode_expansions_and_overflow_are_safe() {
    let s = Show::new("Intro", &[("A", "İ X i")]);
    let mut o = options(&s);
    o.find = "i".into();
    let p = Plan::make(vec![Arc::new(s.clone())], o.clone()).unwrap();
    assert_eq!(p.outputs[0].1.cues[0].text, "İ X 🎵");
    o.find.clear();
    assert!(Plan::make(vec![Arc::new(s.clone())], o.clone()).is_err());
    o.find = "X".into();
    o.to = "y".repeat(4097);
    assert!(Plan::make(vec![Arc::new(s)], o).is_err());
}
use crate::{Cmd, Desk, replace::Change};
use gpui::{Context, Window};
impl Desk {
    pub(crate) fn replacement_pending(&self) -> bool {
        self.replacer.job.is_some()
    }
    pub(crate) fn exercise_replace(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        match step {
            0 => {
                self.handle(Cmd::Page("Show"), w, cx);
                self.selection.project.shows[self.selection.show] = Arc::new(Show::new(
                    "Replace",
                    &[("First", "Greetings team"), ("Second", "Hello team")],
                ));
                self.selection.cue = 0;
                self.changed(w, cx);
                self.handle(Cmd::Take(0), w, cx);
                self.handle(Cmd::Page("Replace"), w, cx);
                self.replacer
                    .find
                    .update(cx, |f, cx| f.set_value("team", w, cx));
                self.replacer
                    .to
                    .update(cx, |f, cx| f.set_value("everyone", w, cx));
                self.handle(Cmd::ReplaceText(Change::Preview), w, cx);
            }
            1 => {
                assert_eq!(
                    self.replacer.plan.as_ref().map(|p| p.count),
                    Some(2),
                    "{} {}",
                    self.status,
                    self.replacer.message
                );
                self.handle(Cmd::ReplaceText(Change::Apply), w, cx);
                assert_eq!(self.cue().text, "Greetings everyone", "{}", self.status);
                assert_eq!(self.show().cues[1].text, "Hello everyone");
                assert_eq!(self.screen.current.as_ref().unwrap().text, "Greetings team");
            }
            _ => {
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.show().cues[1].text, "Hello team");
                self.handle(Cmd::Page("Show"), w, cx);
            }
        }
    }
}
