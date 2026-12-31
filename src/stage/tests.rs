use super::layout::*;
use std::sync::Arc;

#[test]
fn resizing_and_dragging_remain_inside_canvas() {
    let r = Rect([540, 40, 600, 400]);
    assert_eq!(
        r.drag([2000., -2000.], false, false),
        Rect([1320, 0, 600, 400])
    );
    assert_eq!(
        r.drag([2000., 2000.], true, false),
        Rect([540, 40, 1380, 1040])
    );
    assert_eq!(
        r.drag([-2000., -2000.], true, false),
        Rect([540, 40, 64, 36])
    );
    assert_eq!(r.drag([13., -7.], false, true), Rect([560, 40, 600, 400]));
    assert_eq!(r.drag([12., 11.], true, true), Rect([540, 40, 620, 420]));
    assert_eq!(
        Rect([i32::MAX, i32::MIN, i32::MAX, i32::MIN]).fit(),
        Rect([0, 0, 1920, 36])
    );
}

#[test]
fn fsstage_round_trip_keeps_order_and_style() {
    let mut layout = Layout::split();
    layout.items = Kind::ALL.into_iter().map(Item::new).collect();
    layout.items[0].bold = true;
    layout
        .items
        .iter_mut()
        .find(|i| i.kind == Kind::Timer)
        .unwrap()
        .timer = Some("service".into());
    layout.items[2].align = "right".into();
    layout.items[3].visible = false;
    layout
        .items
        .iter_mut()
        .find(|i| i.kind == Kind::Label)
        .unwrap()
        .label = "One line\nDeuxième ligne\n礼拝".into();
    let decoded = Layout::decode(&layout.encode().unwrap()).unwrap();
    assert_eq!(decoded, layout);
}

#[test]
fn reads_freeshow_layout_at_720p() {
    let src = serde_json::json!({"id":"a","name":"Example","settings":{"color":"#2299ff","resolution":{"width":1280,"height":720}},
        "items":{"later":{"type":"slide_text","slideOffset":1,"style":"width: 1200px;left: 40px;height: 160px;top: 540px;font-size: 44px;"},
        "first":{"type":"slide_notes","style":"left: 3.125%;top: 120px;width: 93.75%;height: 400px;"}},
        "itemOrder":["first","later","later","missing"]});
    let decoded = Layout::decode(&serde_json::to_vec(&src).unwrap()).unwrap();
    assert_eq!(decoded.items.len(), 2);
    assert_eq!(decoded.items[0].kind, Kind::Notes);
    assert_eq!(decoded.items[0].rect, Rect([60, 180, 1800, 600]));
    assert_eq!(decoded.items[1].kind, Kind::Next);
    assert_eq!(decoded.items[1].rect, Rect([60, 810, 1800, 240]));
    assert_eq!(decoded.items[1].size, 66);
    assert_eq!(decoded.background, 0x2299ff);
}
#[test]
fn refuses_unsupported_or_invalid_stage_data() {
    assert!(Layout::decode(b"{}").is_err());
    assert!(Layout::decode(br#"{"items":{"bad":{"type":"device"}}}"#).is_err());
    assert!(Layout::decode(br#"{"items":{}}"#).is_err());
    let mut l = Layout::default();
    l.items[0].rect = Rect([1920, 1080, 100, 100]);
    assert!(l.validate().is_err());
    l.items.clear();
    assert!(l.validate().is_err());
}
#[test]
fn stage_persistence_and_delete_keep_the_active_layout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stages.json");
    let mut book = Book::read(&path).unwrap();
    book.layouts.push(Arc::new(Layout::default()));
    book.layouts.push(Arc::new(Layout::split()));
    book.active = Some(1);
    book.write(&path).unwrap();
    let mut loaded = Book::read(&path).unwrap();
    assert_eq!(loaded.layouts, book.layouts);
    assert_eq!(loaded.active, Some(1));
    loaded.remove(0).unwrap();
    assert_eq!(loaded.active, Some(0));
    assert_eq!(*loaded.layouts[0], Layout::split());
    loaded.remove(0).unwrap();
    assert_eq!(loaded.active, None);
    loaded.active = Some(200);
    assert!(loaded.write(&path).is_err());
    assert_eq!(Book::read(&path).unwrap().active, Some(1));
}

// The real GPUI operator test leaves one rendered frame between each step.
impl crate::Desk {
    pub fn exercise_stage(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use super::Action::*;
        use super::Target;
        use crate::Cmd::{Outputs, Page, Stage, ToggleOutput};
        use crate::displays::Action as Display;
        match step {
            0 => {
                self.handle(Page("Stage"), w, cx);
                self.handle(Stage(New(false)), w, cx);
                assert!(self.designer.draft.is_some());
                assert!(self.stage_snapshot().is_none());
            }
            1 => {
                let editor = self.designer.draft.as_mut().unwrap();
                editor.press([100., 160.], 30., w, cx);
                assert_eq!(editor.selected, 3);
                editor.drag([120., 180.]);
                let moved = Rect([60, 150, 1840, 450]);
                assert_eq!(editor.data.items[3].rect, moved);
                editor.press([1898., 598.], 30., w, cx);
                editor.drag([1798., 528.]);
                let resized = Rect([60, 150, 1740, 380]);
                assert_eq!(editor.data.items[3].rect, resized);
                self.handle(Stage(Undo), w, cx);
                assert_eq!(
                    self.designer.draft.as_ref().unwrap().data.items[3].rect,
                    moved
                );
                self.handle(Stage(Redo), w, cx);
                assert_eq!(
                    self.designer.draft.as_ref().unwrap().data.items[3].rect,
                    resized
                );
                self.handle(Stage(Configure(super::options::Change::Offset(-1))), w, cx);
                assert_eq!(
                    self.designer.draft.as_ref().unwrap().data.items[3].offset(),
                    -1
                );
                self.handle(Stage(Undo), w, cx);
                assert_eq!(
                    self.designer.draft.as_ref().unwrap().data.items[3].offset(),
                    0
                );
                self.handle(Stage(Add(Kind::Output)), w, cx);
                self.handle(Stage(Add(Kind::Chat)), w, cx);
                self.handle(Stage(Add(Kind::Label)), w, cx);
                self.designer
                    .draft
                    .as_ref()
                    .unwrap()
                    .text
                    .update(cx, |f, cx| f.set_value("Stage only", w, cx));
                assert!(!self.designer.has_output());
            }
            2 => {
                self.handle(Stage(Save), w, cx);
                assert!(self.designer.has_output(), "{}", self.status);
                for text in ["First", "Next", "Then", "Last"] {
                    self.designer
                        .chat_draft
                        .update(cx, |f, cx| f.set_value(text, w, cx));
                    self.handle(Stage(SendChat), w, cx);
                }
                assert_eq!(
                    self.stage_snapshot().unwrap().chat.as_ref(),
                    "Next\nThen\nLast"
                );
                assert!(
                    !std::fs::read_to_string(super::path())
                        .unwrap()
                        .contains("Last")
                );
                assert!(!self.screen.overlay.contains("Last"));
                let book = Book::read(&super::path()).unwrap();
                assert_eq!(book.active, Some(0));
                assert_eq!(book.layouts[0].items.last().unwrap().label, "Stage only");
                self.handle(ToggleOutput(true), w, cx);
                let output = self.outputs[1].unwrap().read(cx).unwrap();
                assert!(output.snapshot.as_ref().unwrap().has_output());
                self.handle(Outputs(Display::AddStage), w, cx);
                self.handle(
                    Outputs(Display::SetStage(2, Target::Saved(book.keys[0].clone()))),
                    w,
                    cx,
                );
                self.handle(Outputs(Display::Toggle(2)), w, cx);
                let extra = self.outputs[2].unwrap().read(cx).unwrap();
                assert!(extra.stage && extra.snapshot.as_ref().unwrap().has_output());
                assert!(self.displays.style(2).is_err());
                assert_eq!(self.displays.scene_targets().count(), 1);
                assert!(self.displays.register_scene_target(2).is_err());
            }
            3 => {
                self.handle(Stage(Duplicate), w, cx);
                self.handle(Stage(Pick(6)), w, cx);
                self.handle(Stage(Remove), w, cx);
                self.handle(Stage(Save), w, cx);
                assert_eq!(self.designer.book.active, Some(1));
                let primary = self.outputs[1]
                    .unwrap()
                    .read(cx)
                    .unwrap()
                    .snapshot
                    .as_ref()
                    .unwrap();
                let extra = self.outputs[2]
                    .unwrap()
                    .read(cx)
                    .unwrap()
                    .snapshot
                    .as_ref()
                    .unwrap();
                assert_ne!(primary.name(), extra.name());
                assert!(primary.chat.is_empty() && extra.chat.is_empty());
                assert!(!primary.has_output() && extra.has_output());
                assert_eq!(
                    self.stage_dynamic_text("{stage_output_layout}", extra.name()),
                    extra.name()
                );
                self.handle(Stage(Delete), w, cx);
                self.handle(Stage(Confirm), w, cx);
                assert!(!self.designer.has_output());
                assert!(
                    self.outputs[1]
                        .unwrap()
                        .read(cx)
                        .unwrap()
                        .snapshot
                        .is_none()
                );
            }
            4 => {
                self.handle(ToggleOutput(true), w, cx);
                assert!(self.outputs[1].is_none());
                assert!(self.any_stage_open());
                self.handle(Stage(Use(0)), w, cx);
                self.handle(Stage(Delete), w, cx);
                assert!(self.stage_action(Confirm, w, cx).is_err());
                assert_eq!(self.designer.book.layouts.len(), 1);
                self.handle(Outputs(Display::SetStage(2, Target::Builtin)), w, cx);
                assert!(
                    self.outputs[2]
                        .unwrap()
                        .read(cx)
                        .unwrap()
                        .snapshot
                        .is_none()
                );
                self.handle(Outputs(Display::Remove(2)), w, cx);
                self.handle(Outputs(Display::Confirm(2)), w, cx);
                assert_eq!(self.outputs.len(), 2);
                assert!(!self.any_stage_open());
                self.handle(Stage(Delete), w, cx);
                self.handle(Stage(Confirm), w, cx);
                assert!(Book::read(&super::path()).unwrap().layouts.is_empty());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn stage_variable_bindings_round_trip() {
    let src = serde_json::json!({"name":"Scoreboard", "items":{
        "points":{"type":"variable","variable":{"id":"a-1"}},
        "variables#team":{}
    }, "itemOrder":["points","variables#team"]});
    let layout = Layout::decode(&serde_json::to_vec(&src).unwrap()).unwrap();
    assert_eq!(layout.items[0].label, "{#var:a-1}");
    assert_eq!(layout.items[1].label, "{#var:team}");
    let encoded = layout.encode().unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    let first = &doc["items"][doc["itemOrder"][0].as_str().unwrap()];
    assert_eq!(first["type"], "variable");
    assert_eq!(first["variable"]["id"], "a-1");
    assert_eq!(Layout::decode(&encoded).unwrap(), layout);
}

#[test]
fn stage_offsets_skip_disabled_slides_and_clip_the_correct_edge() {
    use super::{
        options::Change::*,
        sources::{index, prepare},
    };
    let mut show = crate::Show::new(
        "Demo",
        &[
            ("Intro", "One\nTwo\nThree"),
            ("Hidden", "Hidden"),
            ("Verse", "Four"),
            ("Chorus", "Five"),
        ],
    );
    show.order()[1]["disabled"] = serde_json::json!(true);
    show.compile().unwrap();
    assert_eq!(index(&show, 0, 1), Some(2));
    assert_eq!(index(&show, 3, -2), Some(0));
    assert_eq!(index(&show, 3, 1), None);
    assert_eq!(index(&show, 0, -1), None);
    let mut item = Item::new(Kind::Current);
    item.change(Offset(-1));
    item.change(Lines(2));
    let cue = &show.cues[0];
    assert_eq!(prepare(cue, Some(&show), &item).text, "Two\nThree");
    item.change(Offset(2));
    assert_eq!(item.kind, Kind::Next);
    assert_eq!(prepare(cue, None, &item).text, "One\nTwo");
    assert_eq!(cue.text, "One\nTwo\nThree");
}

#[test]
fn stage_box_filter_respects_bindings_and_upstream_order() {
    use super::{options::Change::*, sources::prepare};
    let mut show = crate::Show::new("Demo", &[("Verse", "")]);
    let id = show.cues[0].id.clone();
    let item = |s: &str| serde_json::json!({"lines":[{"text":[{"value":s}]}]});
    let mut hidden = item("Audience");
    hidden["bindings"] = serde_json::json!(["output"]);
    show.data["slides"][&id]["items"] = serde_json::json!([item("First"), hidden, item("Last")]);
    show.compile().unwrap();
    let mut box_item = Item::new(Kind::Current);
    let render = |it: &Item| prepare(&show.cues[0], Some(&show), it).text.to_string();
    assert_eq!(render(&box_item), "Last\nFirst");
    box_item.change(Invert);
    assert_eq!(render(&box_item), "First\nLast");
    box_item.change(Box(1));
    assert_eq!(render(&box_item), "Last");
    box_item.change(Box(2));
    assert_eq!(render(&box_item), "");
}

#[test]
fn stage_text_clock_and_tracker_options_round_trip() {
    let src = serde_json::json!({"name":"Worship", "settings":{"labels":true,"labelColor":"#ff4400","showLabelIfEmptySlide":true}, "items":{
        "a":{"type":"slide_text","slideOffset":-2,"lineCount":2,"alignX":"right","align":"flex-start","style":"background-color: #303040;","itemNumber":3,"keepStyle":true,"includeMedia":true,"textFit":"none"},
        "b":{"type":"slide_tracker","tracker":{"type":"group","childProgress":true,"oneLetter":true,"accent":"#7abcde"}},
        "c":{"type":"clock","clock":{"type":"analog","seconds":true}}
    },"itemOrder":["a","b","c"]});
    let layout = Layout::decode(&serde_json::to_vec(&src).unwrap()).unwrap();
    assert_eq!(layout.labels.color, 0xff4400);
    let a = &layout.items[0];
    assert_eq!(a.offset(), -2);
    assert_eq!(a.options.vertical, -1);
    assert_eq!(a.options.panel, Some(0x303040));
    assert_eq!(a.align, "right");
    assert!(a.options.fixed && a.options.media && a.options.keep_style);
    assert_eq!(layout.items[1].options.accent(), 0x7abcde);
    assert_eq!(layout.items[2].options.clock_name(), "Analog");
    assert_eq!(Layout::decode(&layout.encode().unwrap()).unwrap(), layout);
    let mut bad = src;
    bad["items"]["a"]["slideOffset"] = serde_json::json!(1001);
    assert!(Layout::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
}

#[test]
fn tracker_follows_active_group_through_children_in_long_shows() {
    let mut show = crate::Show::new("Set", &[("Verse", "Line"); 100]);
    Arc::make_mut(&mut show.cues[53]).child = true;
    Arc::make_mut(&mut show.cues[51]).disabled = true;
    Arc::make_mut(&mut show.cues[52]).group = "Chorus".into();
    let mut tracker = Item::new(Kind::Position);
    tracker.change(super::options::Change::Short);
    tracker.change(super::options::Change::Child);
    let strip = super::sources::Strip::groups(&show, 53, &tracker);
    assert_eq!(strip.items.len(), 31);
    assert_eq!(strip.items[15], ("C.2".to_owned(), true));
    assert_eq!(strip.items.iter().filter(|(_, active)| *active).count(), 1);
}

#[test]
fn stage_follows_frozen_take_while_operator_edits_the_project() {
    let mut p = crate::Project::empty();
    p.shows[0] = Arc::new(crate::Show::new(
        "Test",
        &[
            ("First", "First"),
            ("Second", "Second"),
            ("Third", "Live {slide_number}"),
        ],
    ));
    let source = crate::dynamic::Source::new(&p, 0, 0, true).unwrap();
    let edited = Arc::make_mut(&mut p.shows[0]);
    edited.order().truncate(1);
    edited.compile().unwrap();
    assert_eq!(p.shows[0].cues.len(), 1);
    let n = super::sources::index(source.live_show(), 0, 2).unwrap();
    assert_eq!(source.resolve(n, chrono::Local::now(), None).text, "Live 3");
}

#[test]
fn legacy_layouts_receive_stable_local_keys_independent_of_names_and_indices() {
    let path = tempfile::tempdir().unwrap();
    let path = path.path().join("stages.json");
    let old = serde_json::json!({"active":0,"layouts":[Layout::default(),Layout::default()]});
    std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let mut book = Book::read(&path).unwrap();
    assert_eq!(book.keys.len(), 2);
    let pinned = book.keys[1].clone();
    assert_ne!(pinned, book.keys[0]);
    Arc::make_mut(&mut book.layouts[1]).name = "Renamed".into();
    book.remove(0).unwrap();
    book.write(&path).unwrap();
    let mut restored = Book::read(&path).unwrap();
    assert_eq!(restored.pinned(&pinned).unwrap().name, "Renamed");
    restored.layouts.push(Arc::new(Layout::split()));
    restored.keys.push(pinned);
    assert!(restored.write(&path).is_err());
}
