use super::*;
use crate::{Cmd, Project, show::make_item};

#[test]
fn clipboard_uses_plain_paragraphs_and_never_evaluates_fields() -> Result<()> {
    let input = "\u{feff}First page\r\n  keep spacing  \r\n  \r\n{show_name}\r[Label]\r# public\r---\rfile:///do-not-read\r\n";
    let s = clipboard(input, &[], Some("demo"))?;
    assert_eq!(s.name(), "First page");
    assert_eq!(s.cues.len(), 2);
    assert_eq!(s.cues[0].text.as_str(), "First page\n  keep spacing  ");
    assert_eq!(
        s.cues[1].text.as_str(),
        "{show_name}\n[Label]\n# public\n---\nfile:///do-not-read"
    );
    assert!(s.cues[1].notes.is_empty());
    assert_eq!(s.data["category"], "demo");
    assert_eq!(s.data["media"], json!({}));
    let mut p = Project::empty();
    p.shows = vec![Arc::new(s)];
    let resolved = crate::dynamic::Grid::new(&p, 0).resolve(1, None).unwrap();
    assert_eq!(resolved.text, p.shows[0].cues[1].text);
    assert_eq!(clipboard(input, &p.shows, None)?.name(), "First page (2)");
    Ok(())
}

#[test]
fn clipboard_size_and_control_limits() {
    for text in [
        "",
        "  \t\r\n",
        "x\0y",
        "a\u{202e}b",
        "a\u{2067}b",
        &"x\n\n".repeat(513),
        &"x".repeat(16385),
        &"x\n".repeat(2049),
    ] {
        assert!(clipboard(text, &[], None).is_err());
    }
}

fn linked() -> Show {
    Show::parse(&json!(["key",{"name":"Test","settings":{"activeLayout":"a"},
        "slides":{"p":{"group":"Opening","notes":"Private","children":[["c",{"legacy":1}]],"items":[make_item("Line one\nLine two\nLine three")]},
        "c":{"group":null,"items":[make_item("Part four\nPart five")]}},
        "layouts":{"a":{"slides":[{"id":"p","transition":{"duration":250},"actions":{"sendMidi":"do-not-repeat"},
            "children":{"c":{"disabled":true,"mediaTransition":{"duration":100},"nextTimer":3}}},{"id":"p","color":"#888888"}]},
            "b":{"slides":[{"id":"p","children":{"c":{"filter":"blur(2px)"}}}]}}
    }]).to_string()).unwrap()
}

#[test]
fn parent_child_repeats_and_inactive_layout_stay_linked() -> Result<()> {
    let s = linked();
    let (next, count) = split::apply(&s, &[0, 1, 2, 3])?;
    assert_eq!(count, 2);
    let text = next
        .cues
        .iter()
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>();
    let expected = ["Line one\nLine two", "Line three", "Part four", "Part five"];
    assert_eq!(text, expected.repeat(2));
    assert!(next.cues[1].child && next.cues[3].child);
    assert_eq!(next.cues[1].id, next.cues[5].id);
    assert_eq!(next.data["slides"]["p"]["children"][1][1]["legacy"], 1);
    assert_eq!(next.options(&next.cues[1])["transition"]["duration"], 250);
    assert_eq!(next.options(&next.cues[5])["color"], "#888888");
    assert!(next.options(&next.cues[1])["actions"].is_null());
    assert!(next.cues[3].disabled && !next.cues[7].disabled);
    assert_eq!(next.cues[3].delay, 0);
    assert_eq!(
        next.options(&next.cues[3])["mediaTransition"]["duration"],
        100
    );
    assert_eq!(
        next.data["layouts"]["b"]["slides"][0]["children"][&next.cues[3].id]["filter"],
        "blur(2px)"
    );
    let roundtrip = Show::parse(&json!([next.key, next.data]).to_string())?;
    assert_eq!(roundtrip.cues.len(), 8);
    assert_eq!(s.cues.len(), 4);
    Ok(())
}

#[test]
fn locks_on_another_occurrence_abort_the_whole_batch() {
    for path in [
        "/layouts/b",
        "/layouts/b/slides/0",
        "/layouts/b/slides/0/children/c",
        "/layouts/a/slides/1",
        "/slides/c/items/0",
        "/slides/p",
        "/slides/c",
    ] {
        for flag in ["readOnly", "locked"] {
            let mut s = linked();
            s.data.pointer_mut(path).unwrap()[flag] = json!(true);
            let before = s.data.clone();
            assert!(split::apply(&s, &[0, 1]).is_err(), "{path} {flag}");
            assert_eq!(s.data, before);
        }
    }
}

#[test]
fn punctuation_and_utf16_split_through_rich_runs_preserve_marker_extensions() -> Result<()> {
    let mut s = Show::new("Test", &[("Intro", "sample")]);
    let key = s.cues[0].id.clone();
    let item = &mut s.data["slides"][&key]["items"][0];
    item["button"] = json!({"press":"example"});
    item["lines"] = json!([{"align":"center","unknown":75,"text":[
        {"style":"font-weight:bold;","value":"🍏 Al"},
        {"style":"color:#eeffee;","value":"pha beta, gamma delta"}],
        "chords":[{"pos":3,"key":"marker-1"},{"pos":15,"key":"marker-2","extra":1}]}]);
    s.compile()?;
    let (s, _) = split::apply(&s, &[0])?;
    assert_eq!(s.cues[0].text.as_str(), "🍏 Alpha beta,");
    assert_eq!(s.cues[1].text.as_str(), "gamma delta");
    let a = &s.data["slides"][&key]["items"][0];
    let b = &s.data["slides"][&s.cues[1].id]["items"][0];
    assert_eq!(a["button"]["press"], "example");
    assert!(b["button"].is_null());
    assert_eq!(a["lines"][0]["chords"].as_array().unwrap().len(), 1);
    assert_eq!(
        b["lines"][0]["chords"][0],
        json!({"pos":0,"key":"marker-2","extra":1})
    );
    assert_eq!(b["lines"][0]["text"][0]["style"], "color:#eeffee;");
    assert_eq!(b["lines"][0]["unknown"], 75);
    Ok(())
}

#[test]
fn scripture_footer_stays_with_each_half_and_last_marker_moves() -> Result<()> {
    let mut s = Show::new("Test", &[("Test 3:1", "Blue sky, silver water\nTest 3:1")]);
    s.data["origin"] = json!("scripture");
    let first = s.cues[0].id.clone();
    s.data["slides"][&first]["customDynamicValues"] =
        json!({"scripture1_text":"Blue sky, silver water","scripture_reference_last":"Test 3:1"});
    let (next, _) = split::apply(&s, &[0])?;
    assert_eq!(next.cues[0].text.as_str(), "Blue sky,\nTest 3:1");
    assert_eq!(next.cues[1].text.as_str(), "silver water\nTest 3:1");
    let a = &next.data["slides"][&first]["customDynamicValues"];
    let b = &next.data["slides"][&next.cues[1].id]["customDynamicValues"];
    assert_eq!(a["scripture1_text"], "Blue sky,");
    assert_eq!(a["scripture_reference_last"], "");
    assert_eq!(b["scripture1_text"], "silver water");
    assert_eq!(b["scripture_reference_last"], "Test 3:1");
    Ok(())
}

#[test]
fn short_or_unbreakable_text_never_creates_a_duplicate() {
    for text in [
        "Short label",
        "abcdefghijklmnopqrstuvwxyz",
        "{long_field_with spaces and a fallback}",
        "\n   \n",
    ] {
        assert!(split::apply(&Show::new("Fixture", &[("Test", text)]), &[0]).is_err());
    }
}

impl Desk {
    pub(crate) fn exercise_slide_tools(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = self.selection.clone();
        let saved_undo = std::mem::take(&mut self.undo);
        let saved_redo = std::mem::take(&mut self.redo);
        let old_lock = self.locked;
        self.page = "Show";
        self.locked = true;
        self.order.clear_marks();
        self.marks = Default::default();
        self.selection.project = Project::empty();
        self.selection.show = 0;
        self.selection.cue = 0;
        let text = "First\r\nSecond\r\nThird\r\n\r\n{show_name}";
        assert!(self.import_clipboard_text(text, w, cx).is_err());
        self.locked = false;
        let count = self.project().shows.len();
        self.import_clipboard_text(text, w, cx).unwrap();
        assert_eq!(self.project().shows.len(), count + 1);
        assert_eq!(self.show().cues.len(), 2);
        self.handle(Cmd::SplitSlide, w, cx);
        assert_eq!(self.show().cues.len(), 3, "{}", self.status);
        assert_eq!(self.show().cues[1].text.as_str(), "Third");
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.show().cues.len(), 2);
        self.handle(Cmd::Undo(true), w, cx);
        assert_eq!(self.show().cues.len(), 3);
        self.handle(Cmd::Undo(false), w, cx);
        self.handle(Cmd::Undo(false), w, cx);
        assert_eq!(self.project().shows.len(), count);
        self.selection = saved;
        self.undo = saved_undo;
        self.redo = saved_redo;
        self.locked = old_lock;
        self.changed(w, cx);
    }
}
