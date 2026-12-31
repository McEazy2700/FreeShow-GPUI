use super::{Change, Symbol, apply, asset, geometry, icons, load};
use serde_json::json;
#[test]
fn bundled_symbols_are_local_svg_geometry() {
    assert_eq!(icons().len(), 122);
    for (name, _, svg) in icons() {
        assert_eq!(load(&asset(name)).unwrap().as_ref(), svg.as_bytes());
        assert!(Symbol::read(&json!({"id":name})).is_some());
        assert!(roxmltree::Document::parse(svg).is_ok());
    }
    assert!(Symbol::read(&json!({"id":"../secret"})).is_none());
}
#[test]
fn safe_masks_keep_aspect_and_ignore_outside_content() {
    let original = r#"<svg width="45" height="90" viewBox="0 0 45 90"><path fill="currentColor" d="M0 0h24v24z"/></svg>"#;
    let normalized = geometry::checked(original).unwrap();
    assert!(normalized.contains("viewBox=\"0 0 45 90\"") && normalized.contains("height=\"256\""));
    for bad in [
        "<svg><script/></svg>",
        "<svg><image href='file:///example'/></svg>",
        "<svg><path onclick='anything'/></svg>",
        "<svg><path fill='url(#f)'/></svg>",
        "<svg viewBox='0 0 NaN 19'><rect/></svg>",
        "<svg><g><use href='#x'/></g></svg>",
    ] {
        assert!(geometry::checked(bad).is_none());
    }
    let mut items = vec![];
    apply(&mut items, Change::Paste, original).unwrap();
    assert_eq!(items[0]["customSvg"], original);
    apply(&mut items, Change::Color(0, 0x33cc99), "").unwrap();
    let v = Symbol::read(&items[0]).unwrap();
    assert_eq!(load(v.0.as_ref()).unwrap().as_ref(), normalized.as_bytes());
}
#[test]
fn moving_scaling_and_unlocking_do_not_drop_metadata() {
    let mut items = vec![];
    apply(&mut items, Change::Insert(4), "").unwrap();
    items[0]["other"] = json!(true);
    apply(&mut items, Change::Move(0, -60, 0), "").unwrap();
    apply(&mut items, Change::Size(0, 40), "").unwrap();
    let l = crate::show::Layer::read(0, &items[0]);
    assert_eq!(l.bounds, [730., 370., 340., 340.]);
    assert!(l.widget.is_some() && !l.editable);
    assert_eq!(items[0]["other"], true);
    items[0]["locked"] = json!(true);
    assert!(apply(&mut items, Change::Delete(0), "").is_err());
    items[0]["locked"] = json!(false);
    apply(&mut items, Change::Delete(0), "").unwrap();
    assert!(items.is_empty());
}
impl crate::Desk {
    pub(crate) fn exercise_symbols(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::Cmd;
        match step {
            0 => {
                self.handle(Cmd::Page("Edit"), w, cx);
                self.handle(Cmd::Icons(0), w, cx);
                self.handle(Cmd::Symbol(Change::Insert(1)), w, cx);
            }
            1 => {
                let layer = self.cue().layers.last().unwrap();
                assert!(
                    matches!(
                        layer.widget.as_deref(),
                        Some(crate::widget::Widget::Icon(_))
                    ),
                    "{}",
                    self.status
                );
                let index = layer.item;
                self.handle(Cmd::Symbol(Change::Move(index, 60, -60)), w, cx);
                self.handle(Cmd::Symbol(Change::Color(index, 0xfeca26)), w, cx);
                self.handle(Cmd::Icons(1), w, cx);
                assert_eq!(self.symbols.first, super::PAGE);
            }
            _ => {
                let layer = self.cue().layers.last().unwrap();
                assert_eq!(layer.bounds, [870., 330., 300., 300.]);
                assert_eq!(layer.fg, 0xfeca26);
                self.handle(Cmd::Symbol(Change::Delete(layer.item)), w, cx);
                self.handle(Cmd::Page("Show"), w, cx);
            }
        }
    }
}
