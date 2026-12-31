use super::{Change::*, Display, PALETTES, STYLES, Visual, apply, render::Mark};
use crate::show::Layer;
use gpui::{EntityId, rgb};
use serde_json::json;
use std::time::Duration;

#[test]
fn all_native_variants_have_bounded_finite_geometry_and_correct_silence() {
    for (i, (kind, _)) in STYLES.iter().enumerate() {
        for (j, (palette, _)) in PALETTES.iter().enumerate() {
            let item = json!({"type":"visualizer","lines":[],"visualizer":{"type":kind,"palette":palette,"padding":64}});
            let visual = Visual::read(&item);
            assert_eq!((visual.kind, visual.palette), (i, j));
            let layer = Layer::read(0, &item);
            assert!(!layer.editable && layer.widget.is_some());
            for (w, h) in [(2., 3.), (128., 72.), (1920., 1080.), (7680., 4320.)] {
                for level in [0., 1.] {
                    let mut count = 0;
                    let finite = |(x, y): (f32, f32)| x.is_finite() && y.is_finite();
                    visual.draw(w, h, 123.5, &[level; 128], |m| {
                        count += 1;
                        match m {
                            Mark::Rect(a, b, _) | Mark::Gradient(a, b, _, _) => {
                                assert!(finite(a) && finite(b) && a.0 < b.0 && a.1 < b.1);
                            }
                            Mark::Glow(p, r, _) => assert!(finite(p) && r > 0. && r.is_finite()),
                            Mark::Path(p, s, _) => {
                                assert!((2..=131).contains(&p.len()) && s >= 0. && s.is_finite());
                                assert!(p.into_iter().all(finite));
                            }
                        }
                    });
                    assert!(count <= 256);
                    assert_eq!(count > 0, i >= 3 || level > 0.);
                }
            }
        }
    }
}

#[test]
fn a_single_live_bin_produces_one_correctly_colored_and_spaced_bar() {
    let visual = Visual::read(&json!({"visualizer":{"color":"#34ff45","padding":"5"}}));
    let mut levels = [0.; 128];
    levels[8] = 0.25;
    let mut marks = vec![];
    visual.draw(1920., 1080., 0., &levels, |m| marks.push(m));
    assert_eq!(marks.len(), 1);
    let Mark::Rect(a, b, c) = marks[0] else {
        panic!("expected bar")
    };
    assert_eq!(a, (120., 810.));
    assert_eq!(b, (130., 1080.));
    assert_eq!(c, rgb(0x34ff45));
}

#[test]
fn editor_preserves_opaque_fields_and_protects_other_or_locked_items() {
    let text = json!({"type":"text","lines":[]});
    let mut items = vec![text.clone()];
    apply(&mut items, Add).unwrap();
    items[0]["visualizer"]["unknown"] = json!([42]);
    for i in 0..STYLES.len() {
        assert_eq!(Visual::read(&items[0]).kind, i);
        apply(&mut items, Style(0)).unwrap();
    }
    for j in 0..PALETTES.len() {
        assert_eq!(Visual::read(&items[0]).palette, j);
        apply(&mut items, Palette(0)).unwrap();
    }
    for change in [
        Padding(0, 127),
        Color(0, Some(0x1289aa)),
        Band(0),
        Size(0, -96),
        Move(0, 30000, -30000),
    ] {
        apply(&mut items, change).unwrap();
    }
    assert_eq!(items[0]["visualizer"]["padding"], 64);
    assert_eq!(items[0]["visualizer"]["color"], "#1289aa");
    assert_eq!(items[0]["visualizer"]["unknown"], json!([42]));
    let b = Layer::read(0, &items[0]).bounds;
    assert_eq!(b, [96., 0., 1824., 285.]);
    apply(&mut items, Full(0)).unwrap();
    assert_eq!(Layer::read(0, &items[0]).bounds, [0., 0., 1920., 1080.]);
    items[0]["locked"] = json!(true);
    let before = items.clone();
    for change in [Delete(0), Style(0), Delete(1), Color(4, None)] {
        assert!(apply(&mut items, change).is_err());
    }
    assert_eq!(items, before);
    items[0]["locked"] = json!(false);
    items[0]["visualizer"] = json!(42);
    assert!(apply(&mut items, Style(0)).is_err());
    apply(&mut items, Delete(0)).unwrap();
    assert_eq!(items, [text]);
    for _ in 0..12 {
        apply(&mut items, Add).unwrap();
    }
    assert!(apply(&mut items, Add).is_err());
}

#[test]
fn one_analysis_per_frame_across_outputs_and_immediate_stop() {
    let mut display = Display::default();
    let now = display.last + Duration::from_millis(40);
    assert!(!display.step(now, true, || panic!("no viewers")));
    for id in [1, 2, 2, 3] {
        display.observe(EntityId::from(id as u64), false);
    }
    assert_eq!(display.viewers.len(), 3);
    assert!(display.step(now, true, || Some([0.7; 128])));
    assert!(!display.step(now, true, || panic!("duplicate")));
    assert_eq!(display.bands, [0.7; 128]);
    assert!(display.step(now, false, || panic!("disabled")));
    assert_eq!(display.bands, [0.; 128]);
    display.observe(EntityId::from(4_u64), true);
    assert!(display.step(now + Duration::from_millis(40), false, || panic!("ambient")));
    assert_eq!(display.bands, [0.; 128]);
}
