use super::*;

fn stroke(history: &mut History, picture: &mut Picture, tool: Tool, a: Pos, b: Pos) {
    history.begin(picture, tool, 0x6024ef, 10, None, a).unwrap();
    history.drag(picture, 10, b);
    history.gesture = None;
}

#[test]
fn one_undo_per_drag_and_redo_preserves_all_its_samples() {
    let mut h = History::default();
    let mut p = Picture::default();
    h.begin(&mut p, Pen, 0xff0000, 10, None, [0., 0.]).unwrap();
    for x in 1..100 {
        h.drag(&mut p, 10, [x as f32, 5.]);
    }
    assert_eq!(p[0].points.as_ref(), &[[0., 0.], [1., 5.], [99., 5.]]);
    let saved = p.clone();
    h.travel(&mut p, false);
    assert!(p.is_empty());
    h.travel(&mut p, true);
    assert!(Arc::ptr_eq(&saved, &p));
    h.travel(&mut p, false);
    stroke(&mut h, &mut p, Marker, [5., 1.], [5., 5.]);
    h.travel(&mut p, true);
    assert_eq!(p[0].tool, Marker);
    assert_eq!(p[0].thickness(), 30.);
}

#[test]
fn fast_eraser_crossing_deletes_only_contacted_strokes_in_one_undo() {
    let mut h = History::default();
    let mut p = Picture::default();
    stroke(&mut h, &mut p, Fill, [0., 0.], [0., 0.]);
    for x in [100., 200., 300.] {
        stroke(&mut h, &mut p, Line, [x, 0.], [x, 400.]);
    }
    let original = p.clone();
    h.begin(&mut p, Eraser, 0, 5, None, [0., 200.]).unwrap();
    assert!(!h.drag(&mut p, 5, [25., 200.]));
    assert!(h.drag(&mut p, 5, [150., 200.]));
    assert!(h.drag(&mut p, 5, [250., 200.]));
    assert_eq!(p.len(), 2);
    assert_eq!(p[0].tool, Fill);
    assert!(Arc::ptr_eq(&p[1].points, &original[3].points));
    h.travel(&mut p, false);
    assert!(Arc::ptr_eq(&p, &original));
}

#[test]
fn undo_cannot_resurrect_after_external_reset() {
    let mut h = History::default();
    let mut p = Picture::default();
    stroke(&mut h, &mut p, Pen, [3., 4.], [5., 6.]);
    h.begin(&mut p, Arrow, 0, 10, None, [0., 0.]).unwrap();
    p = Picture::default();
    assert!(!h.drag(&mut p, 4, [80., 80.]));
    h.travel(&mut p, false);
    assert!(p.is_empty());
    assert!(h.undo.is_empty() && h.redo.is_empty());
}
#[test]
fn shape_preview_updates_without_leaving_trails() {
    let mut h = History::default();
    let mut p = Picture::default();
    for tool in [Ellipse, Rectangle, Line, Arrow] {
        h.begin(&mut p, tool, 0, 10, None, [400., 200.]).unwrap();
        h.drag(&mut p, 10, [810., 560.]);
        let preview = p.clone();
        h.drag(&mut p, 10, [10., 50.]);
        let s = p.last().unwrap();
        assert_eq!(preview.len(), p.len());
        assert_ne!(s.points, preview.last().unwrap().points);
        assert!(s.points.iter().all(|[x, y]| *x <= 400. && *y <= 200.));
        if matches!(tool, Rectangle | Ellipse) {
            assert_eq!(s.points.first(), s.points.last());
            assert!(!s.hit([200., 110.], [220., 125.], 10.));
        }
    }
}
#[test]
fn dotted_path_spacing_and_single_click_survive_svg_export() {
    let mut h = History::default();
    let mut p = Picture::default();
    stroke(&mut h, &mut p, Pen, [3., 3.], [3., 3.]);
    stroke(&mut h, &mut p, Dots, [0., 0.], [100., 0.]);
    stroke(&mut h, &mut p, Fill, [0., 0.], [0., 0.]);
    stroke(&mut h, &mut p, Rectangle, [5., 8.], [35., 28.]);
    let xml = svg(&p);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert_eq!(
        doc.descendants()
            .filter(|e| e.has_tag_name("circle"))
            .count(),
        6
    );
    assert_eq!(
        doc.descendants()
            .find(|e| e.has_tag_name("rect"))
            .unwrap()
            .attribute("fill"),
        Some("#6024ef")
    );
    assert!(doc.descendants().any(|e| e.has_tag_name("polyline")));
}
#[test]
fn saved_drawings_round_trip_and_failed_replace_keeps_previous_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drawings.json");
    assert!(load(&path).unwrap().is_empty());
    let mut h = History::default();
    let mut p = Picture::default();
    stroke(&mut h, &mut p, Arrow, [10., 20.], [700., 230.]);
    let mut drawings = vec![Drawing {
        name: "Early service 🖍".into(),
        strokes: p.clone(),
    }];
    store(&path, &drawings).unwrap();
    Arc::make_mut(&mut drawings[0].strokes)[0].width = 0;
    assert!(store(&path, &drawings).is_err());
    let copy = load(&path).unwrap();
    assert_eq!(copy[0].name, drawings[0].name);
    assert_eq!(svg(&p), svg(&copy[0].strokes));
    std::fs::write(&path, b"[broken").unwrap();
    assert!(load(&path).is_err());
}

impl crate::Desk {
    pub fn exercise_drawing(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::Cmd::{Erase, Lock, Page, Sketch, Undo};
        match step {
            0 => {
                self.handle(Page("Draw"), w, cx);
                self.handle(Erase, w, cx);
                self.handle(Sketch(Action::Width(2)), w, cx);
                self.draw_at([200., 200.], true, cx);
                self.draw_at([600., 200.], false, cx);
                assert_eq!(self.screen.strokes[0].width, 12);
            }
            1 => {
                self.handle(Sketch(Action::Select(Ellipse)), w, cx);
                self.draw_at([720., 360.], true, cx);
                self.draw_at([1320., 720.], false, cx);
                self.drawing
                    .name
                    .update(cx, |f, cx| f.set_value("On screen", w, cx));
                self.handle(Sketch(Action::Save), w, cx);
                assert_eq!(self.drawing.library.len(), 1, "{}", self.status);
            }
            2 => {
                self.handle(Sketch(Action::Select(Eraser)), w, cx);
                self.draw_at([400., 200.], true, cx);
                assert_eq!(self.screen.strokes.len(), 1);
                self.handle(Undo(false), w, cx);
                assert_eq!(self.screen.strokes.len(), 2);
                self.handle(Undo(true), w, cx);
                assert_eq!(self.screen.strokes.len(), 1);
                self.handle(Sketch(Action::Select(Focus)), w, cx);
                self.draw_at([980., 540.], true, cx);
                assert!(self.screen.spot.is_some());
            }
            3 => {
                self.handle(Lock, w, cx);
                assert!(self.screen.spot.is_none());
                self.handle(Sketch(Action::Recall(0)), w, cx);
                self.handle(Erase, w, cx);
                assert_eq!(self.screen.strokes.len(), 1);
                self.handle(Lock, w, cx);
                self.handle(Erase, w, cx);
                assert!(self.screen.strokes.is_empty());
                self.handle(Sketch(Action::Recall(0)), w, cx);
                assert_eq!(self.screen.strokes.len(), 2);
            }
            4 => {
                self.handle(Sketch(Action::Delete(0)), w, cx);
                assert_eq!(self.drawing.deleting, Some(0));
                self.handle(Sketch(Action::Delete(0)), w, cx);
                assert!(self.drawing.library.is_empty());
                self.handle(Sketch(Action::Select(Pointer)), w, cx);
                self.draw_at([300., 200.], true, cx);
                assert!(self.screen.spot.is_some());
            }
            5 => {
                self.handle(Page("Show"), w, cx);
                assert!(self.screen.spot.is_none());
                self.handle(Erase, w, cx);
                assert!(self.screen.strokes.is_empty());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn zoom_keeps_the_pointer_over_the_same_slide_position() {
    let mut spot = Spot {
        tool: Zoom,
        center: [0., 0.],
        size: 200.,
        color: 0,
        trail: None,
        alpha: 204,
    };
    for p in [[0., 0.], [W, H], [500., 320.]] {
        spot.center = p;
        for width in [432., 1920., 3840.] {
            let (expanded, left, top) = spot.zoom(width).unwrap();
            assert_eq!(expanded, width * 2.);
            assert_eq!(p[0] * expanded / W + left, p[0] * width / W);
            assert_eq!(p[1] * expanded / W + top, p[1] * width / W);
        }
    }
    spot.tool = Pointer;
    assert!(spot.zoom(W).is_none());
}
#[test]
fn fast_pointer_events_do_not_accumulate_particles() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut spot = Spot {
        tool: Particles,
        center: [0., 0.],
        size: 10.,
        color: 0,
        trail: None,
        alpha: 204,
    };
    for i in 0..1000 {
        spot.center = [i as f32, 15.];
        spot.add_particle(start + Duration::from_millis(i));
    }
    let trail = spot.trail.as_ref().unwrap();
    assert_eq!(trail.len(), 25);
    assert_eq!(trail[0].1, [500., 15.]);
    assert_eq!(trail[24].1, [980., 15.]);
}
#[test]
fn history_limits_retention_and_clear_is_reversible() {
    let mut h = History::default();
    let mut p = Picture::default();
    for x in 0..45 {
        stroke(&mut h, &mut p, Pen, [x as f32, 1.], [x as f32, 10.]);
    }
    h.replace(&mut p, Picture::default());
    assert!(p.is_empty());
    h.travel(&mut p, false);
    assert_eq!(p.len(), 45);
    for _ in 0..50 {
        h.travel(&mut p, false);
    }
    assert_eq!(p.len(), 6);
    assert_eq!(h.redo.len(), 40);
}

#[test]
fn custom_ink_opacity_survives_persistence_and_export() {
    let mut h = History::default();
    let mut p = Picture::default();
    h.begin(&mut p, Fill, 0x231546, 10, Some(20), [20., 20.])
        .unwrap();
    let bytes = serde_json::to_vec(&p).unwrap();
    let copy: Picture = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(copy[0].alpha(), 51);
    assert!(svg(&copy).contains("opacity=\"0.2000\""));
    assert_eq!(Fill.alpha(None), 204);
}
