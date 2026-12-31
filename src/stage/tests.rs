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
        use crate::Cmd::{Page, Stage, ToggleOutput};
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
                self.handle(Stage(Add(Kind::Output)), w, cx);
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
                let book = Book::read(&super::path()).unwrap();
                assert_eq!(book.active, Some(0));
                assert_eq!(book.layouts[0].items.last().unwrap().label, "Stage only");
                self.handle(ToggleOutput(true), w, cx);
                let output = self.outputs[1].unwrap().read(cx).unwrap();
                assert!(output.snapshot.as_ref().unwrap().has_output());
            }
            3 => {
                self.handle(Stage(Duplicate), w, cx);
                self.handle(Stage(Save), w, cx);
                assert_eq!(self.designer.book.active, Some(1));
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
                self.handle(Stage(Use(0)), w, cx);
                self.handle(Stage(Delete), w, cx);
                self.handle(Stage(Confirm), w, cx);
                assert!(Book::read(&super::path()).unwrap().layouts.is_empty());
            }
            _ => unreachable!(),
        }
    }
}
