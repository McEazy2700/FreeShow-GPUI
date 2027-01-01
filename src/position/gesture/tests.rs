use super::{Drag, GRIP, Grip, Rect, transformed};
use crate::{
    Desk, json,
    position::Group,
    show::{Layer, css},
    string,
};
use gpui::{Modifiers, MouseDownEvent};

fn begin(grip: Grip, bounds: Rect) -> Drag {
    Drag::new([0., 0.], 0.25, grip, vec![(0, bounds)]).unwrap()
}
fn free() -> Modifiers {
    Modifiers {
        alt: true,
        ..Default::default()
    }
}
fn shifted() -> Modifiers {
    Modifiers {
        shift: true,
        ..Default::default()
    }
}
fn close(actual: Rect, expected: Rect) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 0.01, "{actual:?} expected {expected:?}");
    }
}

#[test]
fn scales_snaps_and_constrains_drafts() {
    let mut d = Drag::new(
        [150., 85.],
        0.25,
        Grip::Move,
        vec![(0, [100., 100., 560., 200.])],
    )
    .unwrap();
    assert_eq!(d.apply([165., 87.], free()), [160., 108., 560., 200.]);
    assert_eq!(d.apply([165., 87.], shifted()), [160., 100., 560., 200.]);
    assert_eq!(d.apply([-100., 999.], free()), [0., 880., 560., 200.]);
    d.grip = Grip::SE;
    assert_eq!(d.apply([999., 999.], free()), [100., 100., 1820., 980.]);
    assert_eq!(d.apply([-999., -999.], free()), [100., 100., 32., 24.]);
}

#[test]
fn eight_edges_and_corners_keep_the_opposite_anchor_fixed() {
    for (grip, expected) in [
        (Grip::NW, [440., 320., 440., 220.]),
        (Grip::N, [400., 320., 480., 220.]),
        (Grip::NE, [400., 320., 520., 220.]),
        (Grip::E, [400., 300., 520., 240.]),
        (Grip::SE, [400., 300., 520., 260.]),
        (Grip::S, [400., 300., 480., 260.]),
        (Grip::SW, [440., 300., 440., 260.]),
        (Grip::W, [440., 300., 440., 240.]),
    ] {
        let mut d = begin(grip, [400., 300., 480., 240.]);
        close(d.apply([10., 5.], free()), expected);
        close(d.apply([0., 0.], free()), [400., 300., 480., 240.]);
    }
}

#[test]
fn proportions_symmetric_resize_and_canvas_limits_combine() {
    let rect = [400., 300., 480., 240.];
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let both = Modifiers {
        platform: true,
        ..shifted()
    };
    close(
        begin(Grip::W, rect).apply([30., 0.], shifted()),
        [520., 330., 360., 180.],
    );
    close(
        begin(Grip::S, rect).apply([0., 30.], shifted()),
        [280., 300., 720., 360.],
    );
    close(
        begin(Grip::NW, rect).apply([5., 30.], shifted()),
        [640., 420., 240., 120.],
    );
    close(
        begin(Grip::N, rect).apply([15., -20.], ctrl),
        [400., 220., 480., 400.],
    );
    close(
        begin(Grip::E, rect).apply([10., 0.], both),
        [360., 280., 560., 280.],
    );
    for handle in Grip::ALL {
        for m in [ctrl, both, shifted(), free(), Modifiers::default()] {
            let mut d = begin(handle, rect);
            for x in [-1024., -5., 0., 20., 1200.] {
                for y in [-1000., 0., 900.] {
                    let [l, t, w, h] = d.apply([x, y], m);
                    assert!(l >= -0.01 && t >= -0.01 && w >= 31.99 && h >= 23.99);
                    assert!(l + w <= 1920.01 && t + h <= 1080.01);
                    if m.shift {
                        assert!((w / h - 2.).abs() < 0.001);
                    }
                    if m.control || m.platform {
                        assert!(
                            (l + w / 2. - 640.).abs() < 0.01 && (t + h / 2. - 420.).abs() < 0.01
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn guides_use_visual_tolerance_ignore_perpendicular_motion_and_clear_on_alt() {
    let mut d = begin(Grip::Move, [100., 100., 160., 100.]);
    d.targets[0].insert(1, 480.);
    let plain = Modifiers::default();
    assert_eq!(d.apply([52., 0.], plain), [320., 100., 160., 100.]);
    assert_eq!(d.guides, [Some(480.), None]);
    assert_eq!(d.apply([52., 0.], free()), [308., 100., 160., 100.]);
    assert_eq!(d.guides, [None, None]);
    d.scale = 0.5;
    assert_eq!(d.apply([104., 0.], plain)[0], 320.);
    d.scale = 1.;
    assert_eq!(d.apply([208., 0.], plain)[0], 308.);
    d.grip = Grip::W;
    d.targets[0] = vec![0., 120., 255., 960.];
    close(d.apply([23., 0.], plain), [120., 100., 140., 100.]);
    assert_eq!(d.guides, [Some(120.), None]);
    close(d.apply([200., 0.], plain), [228., 100., 32., 100.]);
    assert_eq!(d.guides, [None, None]);
    d.grip = Grip::E;
    close(d.apply([693., 50.], plain), [100., 100., 860., 100.]);
    assert_eq!(d.guides, [Some(960.), None]);
}

#[test]
fn group_center_does_not_jump_during_standard_move_and_resize() {
    let mut d = Drag::new(
        [0., 0.],
        0.25,
        Grip::Move,
        vec![(0, [160., 160., 400., 400.]), (1, [800., 240., 400., 400.])],
    )
    .unwrap();
    let moved = d.apply([30., 40.], Modifiers::default());
    close(moved, [280., 320., 1040., 480.]);
    d.grip = Grip::SE;
    d.bounds = moved;
    close(
        d.apply([52., 20.], Modifiers::default()),
        [280., 320., 1248., 560.],
    );
}

#[test]
fn imported_transforms_keep_their_proportions_and_original_style() {
    let mut items = json!([{"style":"rotate:25deg;transform-origin:50% 50%;transform:rotate(25deg);color:#ffffff;"}]);
    let mut d = begin(Grip::SE, [50., 100., 480., 240.]);
    d.transformed = transformed(&items[0]);
    let rect = d.apply([30., 1.], Modifiers::default());
    close(rect, [50., 100., 600., 300.]);
    assert_eq!(d.guides, [None, None]);
    let mut positions = Group::default();
    positions.moved.insert(0, rect);
    positions.commit(&mut items).unwrap();
    close(Layer::read(0, &items[0]).bounds, rect);
    for (key, value) in [
        ("rotate", "25deg"),
        ("transform-origin", "50% 50%"),
        ("transform", "rotate(25deg)"),
    ] {
        assert_eq!(css(string(&items[0]["style"]), key), Some(value));
    }
}

#[test]
fn compact_handles_leave_the_center_usable_and_do_not_overflow() {
    let rect = [100., 100., 8., 6.];
    for grip in Grip::ALL {
        let [x, y] = grip.position(rect, 0.25);
        assert!(!((x..=x + GRIP).contains(&104.) && (y..=y + GRIP).contains(&103.)));
        let [x, y] = grip.position([0., 0., 480., 270.], 0.25);
        assert!(x >= 0. && y >= 0. && x + GRIP <= 480. && y + GRIP <= 270.);
    }
    assert!(Drag::new([0., 0.], 0., Grip::E, vec![(0, rect)]).is_none());
}

impl Desk {
    pub(crate) fn exercise_resize_history(&mut self) {
        let origin = self.editor.group_bounds();
        let down = MouseDownEvent::default();
        self.start_gesture(&down, 0.25, Grip::NW, None);
        self.editor.preview_drag([2., 0.], free());
        assert!(!self.editor.position.changed());
        self.editor.preview_drag([10., 10.], free());
        self.editor.preview_drag([16., 20.], free());
        self.editor.finish_gesture(false);
        let changed = self.editor.group_bounds();
        assert_ne!(changed, origin);
        assert!(self.editor.position.restore(false));
        assert_eq!(self.editor.group_bounds(), origin);
        assert!(!self.editor.position.restore(false));
        self.start_gesture(&down, 0.25, Grip::W, None);
        self.editor.preview_drag([24., 0.], free());
        assert!(self.editor.finish_gesture(true));
        assert_eq!(self.editor.group_bounds(), origin);
        assert!(self.editor.position.restore(true));
        assert_eq!(self.editor.group_bounds(), changed);
        self.start_gesture(&down, 0.25, Grip::S, None);
        self.editor.preview_drag([0., -18.], free());
        self.editor.preview_drag([0., 0.], free());
        self.editor.finish_gesture(false);
        assert!(self.editor.position.restore(false));
        assert_eq!(self.editor.group_bounds(), origin);
        self.editor.position = Group::default();
    }
}

#[test]
fn rotated_gesture_uses_visible_box_then_returns_authored_coordinates() {
    let l = Layer::read(
        0,
        &json!({"style":"left:300px;top:300px;width:400px;height:200px;transform: rotate(90deg);transform-origin: 20px 0px;"}),
    );
    let turn = l.rotation.unwrap();
    close(turn.bounds(l.bounds, 1.), [120., 280., 200., 400.]);
    let mut d = begin(Grip::E, l.bounds);
    d.turn = Some(turn);
    d.transformed = true;
    let resized = d.apply([25., 0.], free());
    close(turn.bounds(resized, 1.), [120., 180., 300., 600.]);
    close(resized, [400., 200., 600., 300.]);
    close(d.apply([0., 0.], free()), l.bounds);
    d.grip = Grip::Move;
    close(d.apply([25., 10.], free()), [400., 340., 400., 200.]);
}
