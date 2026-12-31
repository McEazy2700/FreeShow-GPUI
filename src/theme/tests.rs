use super::*;

#[test]
fn eleven_original_palettes_load_with_exact_operator_defaults() {
    assert_eq!(builtins().len(), 11);
    for d in builtins() {
        Palette::from_document(d).unwrap();
    }
    let palette = Palette::from_document(&builtins()[0]).unwrap();
    assert_eq!(
        palette.rgb,
        [
            0x242832, 0x2f3542, 0x191923, 0x12121c, 0xf0008c, 0xf0f0ff, 0xf0f0ff
        ]
    );
    assert_eq!(palette.scale, 1.);
    assert_eq!(Palette::from_document(&builtins()[1]).unwrap().scale, 1.1);
    assert_eq!(
        Palette::from_document(&builtins()[10]).unwrap().rgb[4],
        0x00ff00
    );
}

#[test]
fn operator_color_scope_keeps_classic_default_and_never_rewrites_show_colors() {
    ACTIVE.set(None);
    assert_eq!(tone(0xff54b0), 0xff54b0);
    assert_eq!(u32::from(hover(false)), 0xffffff18);
    let slide = crate::Layer::read(
        0,
        &json!({"lines":[{"text":[{"value":"X","style":"color:#242832;"}]}]}),
    );
    ACTIVE.set(Some(Palette::from_document(&builtins()[2]).unwrap()));
    assert_eq!(tone(0x242832), 0xdadde2);
    assert_eq!(tone(0xf0f0ff), 0x333748);
    assert_eq!(tone(0x123456), 0x123456);
    assert_eq!(slide.fg, 0x242832);
    assert_eq!(crate::show::color("#242832", 0), 0x242832);
    ACTIVE.set(None);
}

#[test]
fn fstheme_import_and_export_preserve_unrecognized_data_and_color_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Service.fstheme");
    let mut d = builtins()[4].clone();
    d["name"] = json!("Service ⭐");
    d["colors"]["secondary"] = json!("rgb(10 48 255 / 0.8)");
    d["extra"] = json!({"border":2,"setting":true});
    model::export(&path, &d).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(serde_json::from_slice::<V>(&bytes).unwrap(), d);
    assert_eq!(read(&path).unwrap(), vec![d.clone()]);
    assert_eq!(Palette::from_document(&d).unwrap().rgb[4], 0x0a30ff);
    let path = dir.path().join("themes.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&json!({"a":d,"b":builtins()[6]})).unwrap(),
    )
    .unwrap();
    assert_eq!(read(&path).unwrap().len(), 2);
}

#[test]
fn builtin_edits_create_copies_and_selection_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("themes.json");
    let mut book = Book::load(&path).unwrap();
    assert!(book.remove().is_err());
    let mut doc = book.get(0).unwrap().clone();
    doc["colors"]["primary"] = json!("#123456");
    book.update(doc, false).unwrap();
    assert_eq!(book.active, builtins().len());
    book.save(&path).unwrap();
    let mut copy = Book::load(&path).unwrap();
    assert_eq!(copy.active, book.active);
    assert_eq!(
        copy.get(copy.active).unwrap()["colors"]["primary"],
        "#123456"
    );
    assert_eq!(builtins()[0]["colors"]["primary"], "#242832");
    copy.remove().unwrap();
    assert_eq!(copy.active, 0);
    assert_eq!(copy.all().count(), builtins().len());
}

#[test]
fn malformed_values_do_not_replace_the_last_readable_store() {
    for raw in [
        json!({}),
        json!({"name":"A","colors":{}}),
        json!({"name":"A","colors":{"primary":"red","text":"black","secondary":"url(http://example.invalid)"}}),
        json!({"name":"A","font":{"size":"NaNem"},"colors":{"primary":"black","text":"white","secondary":"red"}}),
    ] {
        assert!(model::document(raw).is_err());
    }
    let mut doc = builtins()[1].clone();
    doc["extra"] = json!("x".repeat(66000));
    let mut b = Book::default();
    assert!(b.append(doc).is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.json");
    b.save(&path).unwrap();
    b.active = 900;
    assert!(b.save(&path).is_err());
    assert_eq!(Book::load(&path).unwrap().active, 0);
    // Wrappers are accepted during import only. The persisted registry
    // must always be safe to consume directly when restoring selection.
    let wrapper = json!({"theme":builtins()[2]});
    assert_eq!(model::document(wrapper.clone()).unwrap(), builtins()[2]);
    let bad = json!({"active":builtins().len(),"custom":[wrapper]});
    std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
    assert!(Book::load(&path).is_err());
}

impl Desk {
    pub fn exercise_themes(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        use crate::Cmd::{Appearance as A, Page};
        match step {
            0 => {
                self.handle(Page("Themes"), w, cx);
                self.handle(A(Action::Use(2)), w, cx);
                assert_eq!(tone(0x242832), 0xdadde2, "{}", self.status);
                assert_eq!(self.themes.book.active, 2);
            }
            1 => {
                self.handle(A(Action::Role(4)), w, cx);
                self.handle(A(Action::Swatch(0x00aabb)), w, cx);
                self.handle(A(Action::Preview), w, cx);
                assert!(self.themes.preview);
                assert_eq!(tone(0xf0008c), 0x00aabb);
                assert_eq!(Book::load(&path()).unwrap().active, 2);
            }
            2 => {
                self.handle(A(Action::Save), w, cx);
                assert!(!self.themes.preview);
                assert_eq!(self.themes.book.active, builtins().len());
                let doc = self.themes.book.get(self.themes.book.active).unwrap();
                assert_eq!(doc["colors"]["secondary"], "#00AABB");
                assert_eq!(doc["colors"]["secondary-opacity"], "rgba(0, 170, 187, 0.5)");
            }
            3 => {
                self.handle(A(Action::Delete), w, cx);
                assert!(self.themes.draft.as_ref().unwrap().deleting);
                self.handle(A(Action::Delete), w, cx);
                assert_eq!(self.themes.book.active, 0);
                self.handle(A(Action::Swatch(0x447744)), w, cx);
                self.handle(A(Action::Preview), w, cx);
                assert_eq!(tone(0xf0008c), 0x447744);
            }
            4 => {
                self.handle(Page("Show"), w, cx);
                assert!(!self.themes.preview);
                assert_eq!(tone(0xf0008c), 0xf0008c);
                assert_eq!(Book::load(&path()).unwrap().active, 0);
            }
            _ => unreachable!(),
        }
    }
}
