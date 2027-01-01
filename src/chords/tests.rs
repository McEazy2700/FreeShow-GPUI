use super::{notation::*, render::*};
use crate::{Layer, Show};
use serde_json::json;

fn annotated() -> Show {
    let mut show = Show::new("Practice", &[("Intro", "🌍 test")]);
    let id = show.cues[0].id.clone();
    let line = &mut show.data["slides"][&id]["items"][0]["lines"][0];
    line["chords"] = json!([{"id":"stable","pos":3,"key":"F♯m7/B","custom":8}]);
    line["text"] = json!([{"value":"🌍 ","style":"font-size: 72px;"},{"value":"test","style":"color: #ff004e;","customType":"tag"}]);
    show.data["meta"]["key"] = json!("F#m");
    show.compile().unwrap();
    show
}
#[test]
fn offsets_do_not_slice_a_surrogate_or_multibyte_scalar() {
    let text = "🌍é文";
    let marks = [0, 1, 2, 3, 4, 99].map(|pos| Mark {
        pos,
        key: "C".to_owned(),
    });
    let bytes = offsets(text, &marks).map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(bytes, vec![0, 0, 4, 6, 9, 9]);
}
#[test]
fn escaped_markup_and_chord_only_lines_round_trip() {
    let source = "🌍 [Em]text \\[literal\\] \\\\ end\n[B♭]";
    let (text, rows) = parse(source);
    assert_eq!(text, "🌍 text [literal] \\ end\n");
    assert_eq!(rows.marks(0)[0].pos, 3);
    assert_eq!(rows.marks(1)[0].pos, 0);
    assert_eq!(encode(&text, Some(&rows)), source);
    assert_eq!(parse_line("Example [unfinished").0, "Example [unfinished");
    assert_eq!(parse_line("Example []").0, "Example []");
}
#[test]
fn transposes_enharmonics_extensions_and_slash_bass() {
    assert_eq!(transpose("F♯m7/B", 1), "Gm7/C");
    assert_eq!(transpose("A♭maj7/Eb", -2), "Gbmaj7/Db");
    assert_eq!(transpose("C6/9", 2), "D6/9");
    assert_eq!(transpose("C#(add9)", 1), "D(add9)");
    assert_eq!(transpose("Cb", 1), "C");
    assert_eq!(transpose("B#", 1), "C#");
    assert_eq!(transpose("C", -25), "B");
    for s in ["Chorus", "Verse", "A section", "N.C.", "1", "F#word", ""] {
        assert_eq!(transpose(s, 1), s);
    }
    assert_eq!(
        transpose_text("[Chorus] Test [Db]here", 1),
        "[Chorus] Test [D]here"
    );
}
#[test]
fn chord_edits_keep_ids_styles_extensions_and_plain_audience_text() {
    let mut show = annotated();
    let id = show.cues[0].id.clone();
    let (text, rows) = parse("🌍 [Gm7/C]test");
    let source = &mut show.data["slides"][&id]["items"][0];
    let original = source["lines"][0]["text"].clone();
    apply(source, &rows).unwrap();
    assert_eq!(source["lines"][0]["text"], original);
    let v = &source["lines"][0]["chords"][0];
    assert_eq!(v["id"], "stable");
    assert_eq!(v["custom"], 8);
    assert_eq!(v["key"], "Gm7/C");
    let saved = show.export().unwrap();
    let restored = Show::parse(std::str::from_utf8(&saved).unwrap()).unwrap();
    assert_eq!(restored.cues[0].text.as_ref(), text.as_str());
    let layer = &restored.cues[0].layers[0];
    assert_eq!(
        encode(&layer.text, layer.chords.as_deref()),
        "🌍 [Gm7/C]test"
    );
    let mut value = restored.data["slides"][&id]["items"][0].clone();
    apply(&mut value, &parse("🌍 test").1).unwrap();
    assert!(Sheet::read(&value).is_none());
}
#[test]
fn plain_edits_follow_surviving_utf16_suffixes() {
    let show = annotated();
    let mut item = show.data["slides"][&show.cues[0].id]["items"][0].clone();
    let mut l = Layer::read(0, &item);
    l.text = "你好 🌍 test".into();
    crate::formatting::update(&mut item, &l, false);
    assert_eq!(item["lines"][0]["chords"][0]["pos"], 6);
    l.text = "test".into();
    crate::formatting::update(&mut item, &l, false);
    assert_eq!(item["lines"][0]["chords"][0]["pos"], 0);
}
#[test]
fn source_slides_are_transposed_once_even_if_repeated() {
    let mut s = annotated();
    let entry = s.order()[0].clone();
    s.order().push(entry);
    s.compile().unwrap();
    assert_eq!(transpose_show(&mut s, 1).unwrap(), 1);
    assert_eq!(s.data["meta"]["key"], "Gm");
    s.compile().unwrap();
    for cue in &s.cues {
        let mark = &cue.layers[0].chords.as_ref().unwrap().marks(0)[0];
        assert_eq!(mark.key, "Gm7/C");
        assert_eq!(cue.text.as_ref(), "🌍 test");
    }
}
#[test]
fn locked_transpose_does_not_partial_apply() {
    let mut show = annotated();
    let id = show.cues[0].id.clone();
    let mut copy = show.data["slides"][&id].clone();
    copy["locked"] = json!(true);
    show.data["slides"]["locked"] = copy;
    let original = show.data.clone();
    assert!(transpose_show(&mut show, 1).is_err());
    assert_eq!(show.data, original);
}
#[test]
fn chordpro_exports_round_trip_in_the_file_importer() {
    let show = annotated();
    let text = super::export(&show).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("practice.cho");
    std::fs::write(&path, text).unwrap();
    let copy = crate::text::load(&path).unwrap();
    assert_eq!(copy.name(), show.name());
    assert_eq!(copy.cues[0].text, show.cues[0].text);
    let mark = &copy.cues[0].layers[0].chords.as_ref().unwrap().marks(0)[0];
    assert_eq!(mark.pos, 3);
    assert_eq!(mark.key, "F♯m7/B");
    assert_eq!(copy.data["meta"]["key"], "F#m");
}
#[test]
fn pasted_rows_require_explicit_chord_lines() {
    assert_eq!(detect("   Dm\none two").unwrap(), "one[Dm] two");
    assert!(detect("Chorus\nLine two").is_err());
    assert_eq!(detect("Db").unwrap(), "[Db]");
}
#[test]
fn stage_chord_style_handles_legacy_and_current_formats() {
    let mut s = Style::read(&json!({"chords":true}));
    assert!(s.enabled);
    s.change(Setting::Size(5));
    s.change(Setting::Shift(-1));
    s.change(Setting::Color);
    let mut v = json!({});
    v["chords"] = s.write();
    assert_eq!(Style::read(&v), s);
}

// Frame-by-frame operator exercise, in the temporary operator project only.
impl crate::Desk {
    pub fn exercise_chords(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use super::Action;
        use crate::Cmd::{Apply, ChordShow, Chords, New, Page, Take, ToggleOutput};
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                self.handle(New, w, cx);
                self.handle(Page("Edit"), w, cx);
                self.handle(Chords(Action::Open), w, cx);
                assert!(self.editor.chord_mode, "{}", self.status);
                self.editor
                    .body
                    .update(cx, |f, cx| f.set_value("🌍 [F♯m7/B]test", w, cx));
            }
            1 => {
                self.handle(Chords(Action::Transpose(1)), w, cx);
                assert_eq!(crate::value(&self.editor.body, cx), "🌍 [Gm7/C]test");
                self.handle(Apply, w, cx);
                assert_eq!(self.cue().text.as_ref(), "🌍 test", "{}", self.status);
                let mark = &self.cue().layers[0].chords.as_ref().unwrap().marks(0)[0];
                assert_eq!(mark.key, "Gm7/C");
                assert_eq!(mark.pos, 3);
            }
            2 => {
                self.handle(ChordShow(-1), w, cx);
                assert_eq!(
                    crate::value(&self.editor.body, cx),
                    "🌍 [Gbm7/B]test",
                    "{}",
                    self.status
                );
                self.handle(Page("Show"), w, cx);
                self.handle(Take(0), w, cx);
                assert_eq!(
                    self.screen.current.as_ref().unwrap().text.as_ref(),
                    "🌍 test"
                );
                self.handle(Page("Stage"), w, cx);
                self.handle(ToggleOutput(true), w, cx);
            }
            3 => {
                let stage = self.outputs[1].unwrap().read(cx).unwrap();
                let cue = stage.scene.current.as_ref().unwrap();
                assert_eq!(cue.text.as_ref(), "🌍 test");
                assert_eq!(
                    cue.layers[0].chords.as_ref().unwrap().marks(0)[0].key,
                    "Gbm7/B"
                );
                self.handle(ToggleOutput(true), w, cx);
                self.handle(Page("Edit"), w, cx);
                self.handle(Chords(Action::Open), w, cx);
                self.editor
                    .body
                    .update(cx, |f, cx| f.set_value("Scratch", w, cx));
            }
            4 => {
                self.handle(Chords(Action::Cancel), w, cx);
                assert_eq!(crate::value(&self.editor.body, cx), "🌍 test");
                self.handle(Page("Show"), w, cx);
                assert!(self.cue().layers[0].chords.is_some());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn incomplete_markup_cannot_reach_audience_text() {
    let mut item = json!({"lines":[{"text":[{"value":"test"}]}]});
    let original = item.clone();
    for text in ["test [A", "test []", "test [A[B]"] {
        assert!(apply(&mut item, &parse(text).1).is_err());
        assert_eq!(item, original);
    }
}

#[test]
fn transpose_respects_read_only_items_and_protected_occurrences_in_other_layouts() {
    let base = annotated();
    let id = &base.cues[0].id;
    for i in 0..5 {
        let mut show = base.clone();
        show.data["slides"]["extra"] = show.data["slides"][id].clone();
        match i {
            0 => show.data["slides"]["extra"]["items"][0]["readOnly"] = json!(true),
            1 => show.data["slides"]["extra"]["readOnly"] = json!(true),
            2 => show.data["layouts"]["other"] = json!({"locked":true, "slides":[{"id":"extra"}]}),
            3 => {
                show.data["layouts"]["other"] =
                    json!({"slides":[{"id":id,"children":{"extra":{"readOnly":true}}}]})
            }
            _ => {
                show.data["slides"][id]["children"] = json!([["extra", 1]]);
                show.data["slides"][id]["items"] = json!([]);
                show.order()[0]["readOnly"] = json!(true);
            }
        }
        let original = show.data.clone();
        assert!(transpose_show(&mut show, 1).is_err(), "case {i}");
        assert_eq!(show.data, original, "case {i}");
    }
}
