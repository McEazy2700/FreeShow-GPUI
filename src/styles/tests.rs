use super::{
    Renderer,
    model::*,
    panel::{Action, Ink},
};
use crate::{Screen, Show, json};
use std::sync::Arc;

fn live() -> Screen {
    let s = Show::new("Example", &[("A", "One"), ("B", "Two")]);
    let mut scene = Screen::default();
    scene.take(&s, 0);
    scene
}

#[test]
fn old_display_files_keep_original_16_by_9_appearance() {
    let s: Style = serde_json::from_str("{}").unwrap();
    assert_eq!(s, Style::default());
    let r = s.bounds([800., 600.]).unwrap();
    assert_eq!(r.width, 800.);
    assert_eq!(r.top, 75.);
    assert_eq!(r.left, 0.);
    let scene = live();
    let mut renderer = Renderer::default();
    let placed = renderer.prepare(&scene, r.canvas);
    assert!(Arc::ptr_eq(
        scene.current.as_ref().unwrap(),
        placed.current.as_ref().unwrap()
    ));
}
#[test]
fn independent_margins_and_ratio_use_only_available_space() {
    let mut s = Style {
        crop: [10, 50, 30, 20],
        resolution: None,
        ..Default::default()
    };
    let r = s.bounds([870., 640.]).unwrap();
    assert_eq!((r.width, r.left, r.top), (800., 20., 10.));
    assert_eq!(r.canvas.height(800.), 600.);
    s.resolution = Some([1920, 1080]);
    let r = s.bounds([870., 640.]).unwrap();
    assert_eq!(r.top, 85.);
    assert_eq!(r.left, 20.);
    assert!(s.bounds([40., 30.]).is_none());
}
#[test]
fn reject_damaged_styles() {
    for raw in [
        json!({"scale":0}),
        json!({"resolution":[0,100]}),
        json!({"resolution":[8192,180]}),
        json!({"crop":[10000,0,0,0]}),
        json!({"band":0x1000000}),
        json!({"template":{"name":"T","boxes":[]}}),
    ] {
        assert!(
            serde_json::from_value::<Style>(raw)
                .unwrap()
                .validate()
                .is_err()
        );
    }
}
#[test]
fn lower_third_does_not_change_operator_or_hide_media_on_other_outputs() {
    let scene = live();
    let original = &scene.current.as_ref().unwrap().layers[0];
    let mut a = Renderer::new(Preset::Captions.style());
    let mut b = Renderer::new(Preset::Key.style());
    let lower = a.prepare(&scene, Canvas::default());
    let layer = &lower.current.as_ref().unwrap().layers[0];
    assert_eq!(layer.bounds, [64., 740., 1792., 300.]);
    assert_eq!(layer.text, "One");
    assert!(layer.panel.is_some() && layer.bold);
    assert_ne!(original.bounds, layer.bounds);
    let key = b.prepare(&scene, Canvas::default());
    assert!(key.hide_bg);
    assert!(!lower.hide_bg && !scene.hide_bg);
    assert!(key.current.unwrap().layers[0].panel.is_none());
}
#[test]
fn portrait_reflows_text_and_reuses_shaped_layers_across_video_frames() {
    let scene = live();
    let style = Preset::Vertical.style();
    let rect = style.bounds([1080., 1920.]).unwrap();
    let mut r = Renderer::new(style);
    let first = r.prepare(&scene, rect.canvas).current.unwrap();
    let next = r.prepare(&scene, rect.canvas).current.unwrap();
    assert!(Arc::ptr_eq(&first, &next));
    let l = &first.layers[0];
    assert!((l.bounds[3] / 1920. * rect.width - 1728.).abs() < 0.1);
    let mut style = r.style().clone();
    style.fg = Some(0x214365);
    r.set_style(style);
    let changed = r.prepare(&scene, rect.canvas).current.unwrap();
    assert!(!Arc::ptr_eq(&first, &changed));
    assert_eq!(changed.layers[0].fg, 0x214365);
}
#[test]
fn template_override_copies_only_font_and_geometry_and_targets_scripture() {
    let t=Template::read(&json!({"name":"Quiet","items":[{"style":"left:10%;width:80%;",
        "actions":{"startTimer":true},"lines":[{"text":[{"value":"PRIVATE","style":"color:#123456;font-size:43px;font-weight:bold;"}]}]}]})).unwrap();
    let s = Style {
        scripture: Some(Arc::new(t)),
        ..Default::default()
    };
    let bytes = serde_json::to_string(&s).unwrap();
    assert!(!bytes.contains("PRIVATE") && !bytes.contains("actions"));
    let copy: Style = serde_json::from_str(&bytes).unwrap();
    assert_eq!(copy, s);
    let mut r = Renderer::new(copy);
    let mut scene = live();
    let original = scene.current.clone().unwrap();
    scene.previous = Some(original.clone());
    scene.scripture = true;
    let frame = r.prepare(&scene, Canvas::default());
    let c = frame.current.unwrap();
    let l = &c.layers[0];
    assert_eq!(l.text, "One");
    assert_eq!(l.bounds[0], 192.);
    assert_eq!(l.size, 43.);
    assert_eq!(l.fg, 0x123456);
    assert!(l.bold && l.timing.is_none());
    assert!(Arc::ptr_eq(frame.previous.as_ref().unwrap(), &original));
}
impl crate::Desk {
    pub fn exercise_styles(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::Cmd::{AudienceStyle as A, Lock, Page, ToggleOutput};
        match step {
            0 => {
                self.handle(Page("Settings"), w, cx);
                if self.outputs[0].is_none() {
                    self.handle(ToggleOutput(false), w, cx);
                }
                self.handle(A(Action::Edit(0)), w, cx);
                self.handle(A(Action::Preset(Preset::Captions)), w, cx);
                self.style_editor
                    .as_ref()
                    .unwrap()
                    .name
                    .clone()
                    .update(cx, |v, cx| v.set_value("Stream captions", w, cx));
                self.handle(A(Action::SaveNamed), w, cx);
                self.handle(A(Action::Preset(Preset::Original)), w, cx);
                self.handle(A(Action::UseNamed(0)), w, cx);
                assert!(
                    self.api_request(
                        &json!({"action":"change_output_style","styleId":"contrast"}),
                        w,
                        cx
                    )
                    .is_err()
                );
                assert_eq!(self.displays.style(0).unwrap(), Style::default());
                assert_eq!(
                    self.style_editor.as_ref().unwrap().draft.layout,
                    Layout::Lower
                );
            }
            1 => {
                self.handle(A(Action::Apply), w, cx);
                let o = self.outputs[0].unwrap().read(cx).unwrap();
                assert_eq!(o.styles.style().layout, Layout::Lower, "{}", self.status);
                self.handle(A(Action::Live), w, cx);
                self.handle(A(Action::Color(Ink::Text, Some(0x00ff00))), w, cx);
                assert_eq!(self.displays.style(0).unwrap().fg, Some(0x00ff00));
            }
            2 => {
                self.handle(Lock, w, cx);
                self.handle(A(Action::Preset(Preset::Original)), w, cx);
                assert_eq!(self.displays.style(0).unwrap().layout, Layout::Lower);
                self.handle(Lock, w, cx);
                self.handle(A(Action::Preset(Preset::Vertical)), w, cx);
                assert_eq!(
                    self.displays.style(0).unwrap().resolution,
                    Some([1080, 1920])
                );
            }
            3 => {
                let fields = self.style_editor.as_ref().unwrap().fields.clone();
                for (f, s) in fields.iter().zip(["1024", "768", "10", "14", "10", "20"]) {
                    f.update(cx, |v, cx| v.set_value(s, w, cx));
                }
                self.handle(A(Action::Apply), w, cx);
                let s = self.displays.style(0).unwrap();
                assert_eq!(s.crop, [10, 14, 10, 20], "{}", self.status);
                assert_eq!(s.resolution, Some([1024, 768]));
                let raw = std::fs::read(crate::home().join("displays.json")).unwrap();
                let json: crate::V = serde_json::from_slice(&raw).unwrap();
                assert_eq!(json[0]["style"]["crop"], json!([10, 14, 10, 20]));
            }
            4 => {
                self.handle(A(Action::Preset(Preset::Original)), w, cx);
                self.handle(A(Action::Apply), w, cx);
                self.handle(A(Action::Close), w, cx);
                assert_eq!(self.displays.style(0).unwrap(), Style::default());
                let styles = self
                    .api_request(&json!({"action":"get_output_styles"}), w, cx)
                    .unwrap()
                    .unwrap();
                let row = &styles["data"][6];
                assert_eq!(row["name"], "Stream captions");
                assert!(row.get("style").is_none());
                self.api_request(&json!({"action":"change_output_style","styleId":row["id"],"outputId":"audience"}),w,cx).unwrap();
                assert_eq!(
                    self.outputs[0]
                        .unwrap()
                        .read(cx)
                        .unwrap()
                        .styles
                        .style()
                        .layout,
                    Layout::Lower
                );
                self.handle(A(Action::Edit(0)), w, cx);
                self.handle(A(Action::DeleteNamed(0)), w, cx);
                assert_eq!(super::api_styles().unwrap().as_array().unwrap().len(), 7);
                self.handle(A(Action::DeleteNamed(0)), w, cx);
                self.handle(A(Action::Close), w, cx);
                assert!(
                    self.api_request(
                        &json!({"action":"change_output_style","styleId":row["id"]}),
                        w,
                        cx
                    )
                    .is_err()
                );
                assert_eq!(self.displays.style(0).unwrap().layout, Layout::Lower);
                self.api_request(
                    &json!({"action":"id_select_output_style","id":"original"}),
                    w,
                    cx,
                )
                .unwrap();
                assert_eq!(self.displays.style(0).unwrap(), Style::default());
                self.handle(ToggleOutput(false), w, cx);
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn exact_colors_and_font_family_override_only_the_chosen_output() {
    use super::panel::parse_hex;
    assert_eq!(parse_hex(" #32afe1 ").unwrap(), 0x32afe1);
    for bad in ["red", "#5500", "11aabb33", "-00001"] {
        assert!(parse_hex(bad).is_err());
    }
    let s = Style {
        family: Some("Example".into()),
        ..Default::default()
    };
    let mut r = Renderer::new(s);
    let master = live();
    let copy = r.prepare(&master, Canvas::default());
    assert_eq!(
        copy.current.as_ref().unwrap().layers[0].family.as_deref(),
        Some("Example")
    );
    assert_ne!(
        master.current.as_ref().unwrap().layers[0].family.as_deref(),
        Some("Example")
    );
}
