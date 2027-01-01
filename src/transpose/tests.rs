use super::*;
use crate::{Cmd, Selection};

// Synthetic chord annotations only. The audience text deliberately includes
// a literal bracketed letter and a supplementary Unicode scalar.
fn fixture() -> Show {
    let mut s = Show::new(
        "Exercise",
        &[("Opening", "🌿 text [C]"), ("Child", "Detail")],
    );
    let a = &s.cues[0].id.clone();
    let b = &s.cues[1].id.clone();
    s.data["meta"]["key"] = json!("F♯ minor");
    let slides = &mut s.data["slides"];
    slides[a]["children"] = json!([[b,{"custom":"kept"}]]);
    slides[a]["items"][0]["lines"][0]["chords"] = json!([
        {"id":"m1","pos":3,"key":"F♯m7 / B","other":4},
        {"id":"m2","pos":3,"key":"Chorus"}
    ]);
    slides[b]["items"][0]["lines"][0]["chords"] = json!([{"id":"b","pos":99,"key":"E♭"}]);
    slides["spare"] = slides[b].clone();
    slides["spare"]["items"][0]["lines"][0]["chords"][0]["key"] = json!("C6/9");
    let entry = s.order()[0].clone();
    *s.order() = vec![entry.clone(), entry];
    s.data["layouts"]["alternate"] = json!({"name":"Alternate","slides":[{"id":a,"children":{(b.clone()):{"disabled":true}}},{"id":"spare"}]});
    s.compile().unwrap();
    s
}
fn symbol(show: &Show, index: usize) -> &str {
    &show.cues[index].layers[0].chords.as_ref().unwrap().marks(0)[0].key
}
#[test]
fn each_source_changes_once_and_keeps_unicode_positions_and_unknown_properties() {
    let mut s = fixture();
    let a = s.cues[0].id.clone();
    let b = s.cues[1].id.clone();
    assert_eq!(s.cues.len(), 4);
    let mut expected = s.data.clone();
    expected["meta"]["key"] = json!("G minor");
    for (id, symbol) in [
        (a.as_str(), "Gm7 / C"),
        (b.as_str(), "E"),
        ("spare", "C#6/9"),
    ] {
        expected["slides"][id]["items"][0]["lines"][0]["chords"][0]["key"] = json!(symbol);
    }
    assert_eq!(transpose_show(&mut s, 1).unwrap(), 3);
    assert_eq!(s.data, expected);
    s.compile().unwrap();
    assert_eq!(symbol(&s, 0), "Gm7 / C");
    assert_eq!(symbol(&s, 0), symbol(&s, 2));
    assert_eq!(symbol(&s, 1), symbol(&s, 3));
    assert_eq!(s.cues[0].text.as_ref(), "🌿 text [C]");
    let restored = Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap()).unwrap();
    assert_eq!(restored.data["slides"], expected["slides"]);
    assert_eq!(restored.data["layouts"], expected["layouts"]);
}

#[test]
fn protective_and_malformed_content_cannot_leave_partial_results() {
    let original = fixture();
    let a = &original.cues[0].id;
    let b = &original.cues[1].id;
    for n in 0..16 {
        let mut s = original.clone();
        let other = &mut s.data["layouts"]["alternate"];
        match n {
            0 => other["locked"] = json!(true),
            1 => other["slides"][0]["children"][b]["readOnly"] = json!(true),
            2 => other["slides"][0]["locked"] = json!("false"),
            3 => s.data["slides"][a]["children"][0][1]["readOnly"] = json!(true),
            4 => s.data["slides"][b]["items"][0]["lines"][0]["chords"][0]["locked"] = json!(true),
            5 => s.data["slides"][b]["items"][0]["lines"][0]["readOnly"] = json!(true),
            6 => s.data["slides"]["spare"]["items"][0]["locked"] = json!(true),
            7 => s.data["meta"]["readOnly"] = json!(true),
            8 => s.data["timestamps"] = json!(42),
            9 => s.data["slides"]["spare"]["items"][0]["lines"][0]["chords"] = json!(false),
            10 => s.data["slides"][a]["children"] = json!([false]),
            11 => s.data["slides"][b]["items"][0]["lines"][0]["chords"][0]["pos"] = json!(-1),
            12 => s.data["slides"][b]["items"][0]["lines"][0]["chords"][0]["key"] = json!(null),
            13 => s.data["readOnly"] = json!(true),
            14 => {
                s.data["slides"][a]["items"][0]["lines"][0]["chords"][0]["key"] =
                    json!("X".repeat(257))
            }
            _ => {
                s.data["slides"]["wrapper"] = json!({"locked":true,"children":[a]});
                s.data["slides"][a]["children"] = json!([b, "wrapper"]);
            }
        }
        let before = s.data.clone();
        assert!(transpose_show(&mut s, -1).is_err(), "case {n}");
        assert_eq!(s.data, before, "case {n}");
    }
    let mut s = original.clone();
    s.data["slides"][a]["items"][0]["lines"][0]["chords"][0]["locked"] = json!(true);
    assert!(model::check_draft(&s, a, 0).is_err());
    let mut s = original.clone();
    s.data["slides"]["other"] = json!({"locked":true,"items":[]});
    assert_eq!(transpose_show(&mut s, 1).unwrap(), 3);
}

#[test]
fn metadata_key_picker_has_twelve_unique_destinations_and_preserves_modes() {
    use model::shift_key;
    assert_eq!(shift_key("  C♭ major ", 1).as_deref(), Some("  C major "));
    assert_eq!(shift_key("Emin", -1).as_deref(), Some("Ebmin"));
    assert_eq!(shift_key("B♯m", 1).as_deref(), Some("C#m"));
    for text in ["", "Ø", "Bridge", "Chorus", "A capo 4", "F#sus4/E"] {
        assert!(shift_key(text, 1).is_none());
    }
    let buttons = (-5..=6)
        .map(|step| shift_key("C minor", step).unwrap())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(buttons.len(), 12);
    for n in [-128, -12, 0, 12, 127] {
        assert!(transpose_show(&mut fixture(), n).is_err());
    }
}

#[test]
fn preserved_labels_and_chord_only_rows_do_not_change_lyric_runs() {
    let mut s = Show::new("Labels", &[("Title", "[B]")]);
    s.data["meta"]["key"] = json!("G");
    let unchanged = s.data.clone();
    assert!(transpose_show(&mut s, 1).is_err());
    assert_eq!(s.data, unchanged);
    let key = s.cues[0].id.clone();
    let line = &mut s.data["slides"][&key]["items"][0]["lines"][0];
    line["text"] = json!([]);
    line["chords"] = json!([{"key":"N.C."},{"key":"Bridge"},{"key":"A/word"},{"key":" B♭maj7 / F "},{"key":"G7(♭9,♯11)"}]);
    assert_eq!(transpose_show(&mut s, -1).unwrap(), 2);
    let line = &s.data["slides"][&key]["items"][0]["lines"][0];
    assert_eq!(line["text"], json!([]));
    assert_eq!(
        line["chords"],
        json!([{"key":"N.C."},{"key":"Bridge"},{"key":"A/word"},{"key":" Amaj7 / E "},{"key":"Gb7(♭9,♯11)"}])
    );
}

#[test]
fn requests_cannot_address_an_ambiguous_unsupported_or_protected_project_row() {
    let mut p = Project::empty();
    p.shows.push(Arc::new(fixture()));
    let id = p.shows[1].key.clone();
    assert_eq!(locate(&p, 0, &id).unwrap(), 1);
    assert_eq!(locate(&p, 0, "active").unwrap(), 0);
    assert!(locate(&p, 0, "missing").is_err());
    for data in [
        json!({"manifest":{"project":{"locked":true}}}),
        json!({"entries":{(id.clone()):{"entry":{"readOnly":true}}}}),
        json!({"entries":{(id.clone()):{"locked":"false"}}}),
        json!({"entries":{(id.clone()):{"entry":{"type":"audio"}}}}),
        json!({"entries":[]}),
    ] {
        p.interchange_data = Some(Arc::new(data));
        assert!(locate(&p, 0, &id).is_err());
    }
    p.interchange_data = None;
    p.shows.push(p.shows[1].clone());
    assert!(locate(&p, 0, &id).is_err());
    assert!(locate(&p, 1, "active").is_err());
    assert_eq!(
        Request::parse(&json!({"action":"transpose_show_down"})).unwrap(),
        Request {
            id: "active".into(),
            step: -1
        }
    );
    for data in [
        json!({"action":"transpose_show_down","showId":"a"}),
        json!({"action":"transpose_show_up","id":""}),
        json!({"action":"transpose_show_up","id":null}),
        json!({"action":"transpose_show_up","id":"a\n"}),
        json!({"action":"transpose_show_up","step":2}),
        json!({"action":"transpose_show_up","id":"a".repeat(257)}),
    ] {
        assert!(Request::parse(&data).is_err());
    }
}

impl Desk {
    pub(crate) fn exercise_transpose(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        assert!(!self.locked);
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.page,
            std::mem::take(&mut self.undo),
            std::mem::take(&mut self.redo),
            self.advance_on_end,
        );
        let mut project = Project::empty();
        let first = Arc::new(fixture());
        let second = Arc::new(fixture());
        project.shows = vec![first.clone(), second.clone()];
        self.selection = Selection {
            project,
            show: 0,
            cue: 2,
        };
        self.screen = Default::default();
        self.page = "Show";
        self.changed(w, cx);
        self.screen.take(&first, 2);
        let live = self.screen.current.clone().unwrap();
        let up = json!({"action":"transpose_show_up"});
        let down = json!({"action":"transpose_show_down","id":second.key});
        self.page = "Edit";
        assert!(self.api_request(&up, w, cx).is_err());
        self.page = "Show";
        self.locked = true;
        assert!(self.api_request(&up, w, cx).is_err());
        self.locked = false;
        self.editor.styled = true;
        assert!(self.api_request(&up, w, cx).is_err());
        self.editor.styled = false;
        assert!(
            self.api_request(&json!({"action":"transpose_show_up","id":"missing"}), w, cx)
                .is_err()
        );
        assert_eq!(self.undo.len(), 0);
        assert!(self.api_request(&up, w, cx).unwrap().is_none());
        assert_eq!(symbol(self.show(), 2), "Gm7 / C");
        assert_eq!(self.undo.len(), 1);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().data, first.data);
        self.handle(Cmd::Undo(true), w, cx);
        assert_eq!(self.show().data["meta"]["key"], "G minor");
        self.api_request(&down, w, cx).unwrap();
        assert_eq!(self.undo.len(), 2);
        assert_eq!(symbol(&self.project().shows[1], 2), "Fm7 / Bb");
        assert_eq!((self.selection.show, self.selection.cue), (0, 2));
        assert!(Arc::ptr_eq(&live, self.screen.current.as_ref().unwrap()));
        self.handle(Cmd::Page("Edit"), w, cx);
        self.handle(Cmd::ChordShow(-1), w, cx);
        assert!(self.editor.chord_mode, "{}", self.status);
        assert_eq!(symbol(self.show(), 2), "Gbm7 / B");
        self.editor
            .body
            .update(cx, |f, cx| f.set_value("[D", w, cx));
        self.handle(Cmd::ChordShow(2), w, cx);
        assert_eq!(self.undo.len(), 3);
        self.editor
            .body
            .update(cx, |f, cx| f.set_value("🌿 [F]changed", w, cx));
        self.handle(Cmd::ChordShow(2), w, cx);
        assert_eq!(self.undo.len(), 4, "{}", self.status);
        assert_eq!(symbol(self.show(), 0), "G");
        assert_eq!(self.cue().text.as_ref(), "🌿 changed");
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(symbol(self.show(), 0), "Gbm7 / B");
        assert_eq!(self.cue().text.as_ref(), "🌿 text [C]");
        (
            self.selection,
            self.screen,
            self.page,
            self.undo,
            self.redo,
            self.advance_on_end,
        ) = saved;
        self.changed(w, cx);
        self.sync(cx);
    }
}
