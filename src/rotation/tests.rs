use super::{Layer, Rotation, Turn};
use serde_json::json;

fn close(actual: [f32; 4], expected: [f32; 4]) {
    for (v, w) in actual.into_iter().zip(expected) {
        assert!((v - w).abs() < 0.001, "{actual:?} expected {expected:?}");
    }
}

#[test]
fn css_angles_and_authored_pivots_match_screen_clockwise_coordinates() {
    let box_ = [100., 200., 300., 80.];
    for style in [
        "transform:rotate(90deg);",
        "rotate:0.25turn",
        "transform: rotateZ(100grad)",
        "rotate:1.5707963268rad",
        "rotate:45deg;transform:rotate(45deg)",
    ] {
        let r = Rotation::parse(style).unwrap();
        close(r.bounds(box_, 1.), [210., 90., 80., 300.]);
        assert!(r.contains([0., 148.], [300., 80.]));
        assert!(!r.contains([45., 0.], [300., 80.]));
    }
    let r = Rotation::parse("transform: rotate(-90deg);transform-origin:top left;").unwrap();
    close(r.bounds(box_, 1.), [100., -100., 80., 300.]);
    let r = Rotation::parse("rotate:180deg;transform-origin: 20px 75% 0px").unwrap();
    close(r.bounds(box_, 1.), [-160., 240., 300., 80.]);
    close(
        r.bounds(box_.map(|n| n * 0.25), 0.25),
        [-40., 60., 75., 20.],
    );
}

#[test]
fn diagonal_hit_rejects_empty_corners_and_accepts_rotated_surface() {
    let r = Rotation::parse("transform:rotate(45deg)").unwrap();
    let extent = 600. / 2f32.sqrt();
    let offset = (500. - extent) * 0.5;
    close(
        r.bounds([0., 200., 500., 100.], 1.),
        [offset, offset, extent, extent],
    );
    assert!(r.contains([166., 166.], [500., 100.]));
    assert!(!r.contains([155., -155.], [500., 100.]));
    let mut pts = [[0., 0.], [500., 0.], [500., 100.], [0., 100.]];
    Turn::new(45.).points(&mut pts, [500., 100.]);
    Turn::new(-45.).points(&mut pts, [500., 100.]);
    close(
        [pts[0][0], pts[0][1], pts[2][0], pts[2][1]],
        [0., 0., 500., 100.],
    )
}

#[test]
fn rejects_unsupported_untrusted_and_no_op_transforms() {
    for style in [
        "",
        "rotate:NaNdeg",
        "transform:rotate(infturn)",
        "rotate:30",
        "rotate:360deg",
        "transform: rotate(180deg) translateX(20px)",
        "transform:scale(1);rotate:90deg",
        "rotate:90deg;transform-origin:NaN% 0px",
        "transform:rotate3d(0,0,1,30deg)",
        "filter:hue-rotate(90deg);",
    ] {
        assert!(Rotation::parse(style).is_none(), "{style}");
    }
}

#[test]
fn reads_show_without_changing_bounds_and_keeps_crop_privacy() {
    let mut obj = json!({"type":"media","src":"file.png","style":"top:145px;left:150px;width:820px;height:480px;transform:rotate(90deg)"});
    let before = obj.clone();
    let l = Layer::read(5, &obj);
    assert_eq!(l.bounds, [150., 145., 820., 480.]);
    close(
        l.rotation.unwrap().bounds(l.bounds, 1.),
        [320., -25., 480., 820.],
    );
    assert_eq!(obj, before);
    obj["cropping"] = json!({"left":35,"type":"clip"});
    let clipped = Layer::read(5, &obj);
    let turn = clipped.rotation.unwrap();
    // Clipping 287 px on the left moves the turned top edge, retaining
    // the original center pivot, not the center of what remains.
    close(turn.bounds(l.bounds, 1.), [320., 262., 480., 533.]);
    assert!(turn.contains([0., 266.], [820., 480.]));
    assert!(!turn.contains([0., 270.], [820., 480.]));
    obj["cropping"]["type"] = json!("ppt");
    let zoomed = Layer::read(5, &obj);
    close(
        zoomed.rotation.unwrap().bounds(l.bounds, 1.),
        [320., -25., 480., 820.],
    );
    obj["cropping"] = json!({"top":9999});
    assert!(Layer::read(5, &obj).rotation.is_none());
    obj["cropping"] = json!(null);
    obj["src"] = json!("anim.gif");
    assert!(Layer::read(5, &obj).rotation.is_none());
}

#[test]
fn interactive_output_buttons_do_not_rotate_away_from_their_action_regions() {
    let obj = json!({"style":"width:500px;height:200px;transform:rotate(60deg);background:#ff0000","button":{"press":"go"}});
    let l = Layer::read(3, &obj);
    assert!(l.button.is_some() && l.rotation.is_none());
}

#[test]
fn empty_multi_line_panel_does_not_require_glyph_outlines() {
    let l = Layer::read(
        0,
        &json!({"style":"background:#00ff00;transform: rotate(30deg)","lines":[{"text":[{"value":" "}]},{"text":[]}]}),
    );
    assert!(l.rotation.is_some() && !super::has_ink(&l));
}

#[test]
fn crop_rotation_retains_pixel_pivot_for_output_resize_and_inverse_hits() {
    let l = Layer::read(
        1,
        &json!({
            "src":"example.jpeg", "type":"media",
            "style":"left:160px;top:240px;width:400px;height:200px;transform:rotate(-90deg);transform-origin:40px 75%",
            "cropping":{"type":"clip","left":25,"right":12.5,"bottom":50,"top":10}
        }),
    );
    let r = l.rotation.unwrap();
    // Pivot [200,390]. The viewport spans [260,510] x [260,340].
    close(r.bounds(l.bounds, 1.), [70., 80., 80., 250.]);
    close(
        r.bounds(l.bounds.map(|x| x * 0.25), 0.25),
        [17.5, 20., 20., 62.5],
    );
    close(
        r.bounds([160., 240., 800., 400.], 1.),
        [-60., -120., 160., 500.],
    );
    assert_eq!(r.origin(400., 200.), [40., 150.]);
    let d = r.at(45.);
    for (point, hit) in [
        ([124., 39.], true),
        ([-124., -39.], true),
        ([126., 0.], false),
        ([0., 41.], false),
    ] {
        assert_eq!(d.contains(Turn::new(45.).vector(point), [400., 200.]), hit);
    }
}

#[test]
fn lock_out_unsafe_or_time_varying_cropped_inputs() {
    let mut item =
        json!({"src":"a.png", "type":"media", "cropping":{"left":10}, "style":"rotate:30deg"});
    for src in ["a.webp", "a.gif", "a.mp4", "//host/example.jpeg"] {
        item["src"] = json!(src);
        // Inspect eligibility as a picture. Items with no eligible local
        // image can still have a plain panel, but will never load pixels.
        let layer = Layer::read(0, &item);
        assert!(layer.rotation.is_none() || layer.image.is_none());
    }
    item["src"] = json!("a.png");
    item["button"] = json!({"press":"go"});
    assert!(Layer::read(0, &item).rotation.is_none());
    item["button"] = json!(null);
    for bad in [
        json!({"type":"other","left":10}),
        json!({"type":"clip","top":50,"bottom":50}),
        json!({"top":"NaN"}),
        json!({"left":-1}),
    ] {
        item["cropping"] = bad;
        let layer = Layer::read(0, &item);
        assert!(layer.rotation.is_none());
        assert!(Rotation::editable("", &layer).is_none());
    }
}
