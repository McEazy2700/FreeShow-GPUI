use super::{
    editor::{PRESETS, change},
    *,
};
use crate::{
    Cmd, Desk,
    decoration::{Panel, paint},
    show::{Layer, Show, make_item, string},
};
use gpui::Context;
use serde_json::json;

const SIZE: [f32; 4] = [0., 0., 640., 360.];
#[test]
fn shapes_are_normal_boxes_and_roundtrip_with_rich_text() {
    let mut s = Show::new("Shape test", &[("Intro", "Caption")]);
    let cue = s.cues[0].clone();
    assert_eq!(append(&mut s, &cue).unwrap(), 1);
    s.compile().unwrap();
    assert_eq!(s.cues[0].text.as_ref(), "Caption");
    let target = &mut s.data["slides"][&cue.id]["items"][1];
    target["lines"][0]["text"] = json!([{"value":"Green","style":"color:#00ff00;"},{"value":" and blue","style":"color:#0000ff;"}]);
    target["extra"] = json!({"custom":42});
    let original = target.clone();
    for a in [
        Action::Preset(3),
        Action::Border("dashed"),
        Action::Gradient(2),
        Action::Padding(8),
        Action::Opacity(-30),
    ] {
        change(target, SIZE, a).unwrap();
    }
    assert_eq!(original["extra"], target["extra"]);
    assert_eq!(original["lines"], target["lines"]);
    let style = string(&target["style"]);
    let panel = Panel::read(style, SIZE).unwrap();
    assert_eq!(panel.padding, [8.; 4]);
    assert_eq!(panel.stroke.unwrap().0, 6.);
    assert_eq!(panel.opacity, 0.7);
    assert!(style.contains("clip-path:polygon("));
    assert_eq!(order(&mut s, &cue, 1, false).unwrap(), 0);
    let s2 = Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap()).unwrap();
    assert_eq!(s2.cues[0].layers[0].text, "Green and blue");
    assert_eq!(s2.cues[0].layers[0].bounds, [640., 360., 640., 360.]);
    assert_eq!(s2.data, s.data);
}
#[test]
fn all_shapes_are_bounded_and_safe_for_thumbnails() {
    for &(_, _, clip) in PRESETS.iter().skip(1) {
        let shape = Shape::read(clip, 640., 360.).unwrap();
        for scale in [0.01, 0.125, 1., 2.] {
            let points = shape.points([640. * scale, 360. * scale], scale, 0.);
            assert!((3..=160).contains(&points.len()));
            for [x, y] in points {
                assert!((0.0..=640. * scale).contains(&x));
                assert!((0.0..=360. * scale).contains(&y));
            }
        }
    }
    for clip in [
        "polygon(NaN 0,0 1,1 0)",
        "polygon(0 1,1 0)",
        "ellipse(inf 5)",
        "url(http://other/shape)",
        "polygon(0 0,0 0,5 5)",
    ] {
        assert!(Shape::read(clip, 100., 100.).is_none());
    }
    let huge = format!("polygon({}1 2)", "0 0,1 2,".repeat(40));
    assert!(Shape::read(&huge, 100., 100.).is_none());
}
#[test]
fn edits_preserve_unrelated_styles_and_honor_locks() {
    let mut item = make_item("Header");
    item["style"] = json!(
        "transform:rotate(10deg);border-radius:12px 8px 4px;border-bottom-left-radius:16px;border:5px double rgba(255,0,0,.8);background:linear-gradient(90deg,#fff,#000);padding:12px 8px;"
    );
    change(&mut item, SIZE, Action::Radius(Some(2), 12)).unwrap();
    change(&mut item, SIZE, Action::Width(2)).unwrap();
    change(&mut item, SIZE, Action::Fill(Some(0xab1234))).unwrap();
    let style = string(&item["style"]);
    let panel = Panel::read(style, SIZE).unwrap();
    assert_eq!(panel.corners, [12., 8., 16., 16.]);
    assert_eq!(panel.padding, [12., 8., 12., 8.]);
    assert_eq!(panel.stroke, Some((7., paint("rgba(255,0,0,.8)").unwrap())));
    assert_eq!(css(style, "border-style"), Some("double"));
    assert_eq!(css(style, "transform"), Some("rotate(10deg)"));
    assert!(css(style, "background").is_none());
    assert_eq!(css(style, "background-color"), Some("#ab1234"));
    item["locked"] = json!(true);
    let before = item.clone();
    assert!(change(&mut item, SIZE, Action::Preset(0)).is_err());
    assert_eq!(before, item);
}
#[test]
fn shadow_controls_preserve_inset_and_alpha() {
    let mut item = make_item("Inner");
    item["style"] = json!("box-shadow:inset 8px 4px 12px 1px rgb(0 0 0 / 0.5);");
    change(&mut item, SIZE, Action::ShadowAdjust(2, -2)).unwrap();
    change(&mut item, SIZE, Action::ShadowInk(0x556677)).unwrap();
    let panel = Panel::read(string(&item["style"]), SIZE).unwrap();
    assert!(panel.inset);
    assert_eq!(
        panel.shadow.unwrap(),
        ([8., 4., 10., 1.], paint("rgba(85,102,119,.5)").unwrap())
    );
}
#[test]
fn pptx_preset_geometry_maps_to_editable_vector() {
    let shape = powerpoint(
        "rightArrow",
        0x419abc7f,
        "left:5px;top:10px;width:160px;height:90px;",
    )
    .unwrap();
    let layer = Layer::read(0, &shape);
    assert!(layer.editable && layer.image.is_none() && layer.panel.is_some());
    assert_eq!(layer.bounds, [5., 10., 160., 90.]);
    assert_eq!(
        css(string(&shape["style"]), "background-color"),
        Some("#419abc7f")
    );
    assert_eq!(box_name(&shape, 0), "Arrow 1");
    assert!(powerpoint("unknown", 0, "").is_none());
}
impl Desk {
    pub(crate) fn exercise_shapes(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        use Cmd::{AddShape, Apply, New, Page, Shape as S, ShapeOrder, Undo};
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Page("Show"), w, cx);
                self.handle(New, w, cx);
                self.handle(AddShape, w, cx);
                assert_eq!(self.editor.style.item, 1, "{}", self.status);
                assert!(self.editor.shape_tools);
            }
            1 => {
                for a in [
                    Action::Preset(3),
                    Action::Gradient(0),
                    Action::Border("dashed"),
                    Action::Shadow("12px 16px 12px #00000088"),
                ] {
                    self.handle(S(a), w, cx);
                }
                assert!(self.editor.changed(self.show(), cx));
            }
            2 => {
                self.handle(S(Action::Preset(4)), w, cx);
                self.handle(S(Action::Gradient(2)), w, cx);
                self.editor
                    .body
                    .update(cx, |f, cx| f.set_value("Hello", w, cx));
                self.handle(Apply, w, cx);
                assert_eq!(self.cue().layers[1].text, "Hello", "{}", self.status);
            }
            3 => {
                self.handle(ShapeOrder(false), w, cx);
                assert_eq!(self.cue().layers[0].text, "Hello", "{}", self.status);
                self.handle(Undo(false), w, cx);
                assert_eq!(self.cue().layers[1].text, "Hello");
            }
            _ => {
                self.handle(Page("Show"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                assert!(self.cue().layers[1].panel.is_some());
            }
        }
    }
}
