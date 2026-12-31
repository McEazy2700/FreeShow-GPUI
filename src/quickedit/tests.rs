use super::*;
use merge::review;
fn fixture() -> Show {
    let mut s = Show::new(
        "Workshop",
        &[
            ("Intro", "Overview"),
            ("Break", "Refreshments"),
            ("Break", "Discussion"),
            ("Closing", "Questions?"),
        ],
    );
    let top = s.cues[0].id.clone();
    let child = s.cues[1].id.clone();
    let parent = &mut s.data["slides"][&top];
    parent["children"] = json!([[child,{"future":true}]]);
    parent["notes"] = json!("Private agenda");
    parent["items"][0]["lines"][0]["text"] = json!([{"style":"color:#ff00ff;","value":"Over"},{"style":"font-size:82px;","value":"view","special":42}]);
    let mut second = crate::show::make_item("Bienvenue");
    second["language"] = json!("fr");
    parent["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"shape","style":"background-color:#111111;"}));
    parent["items"].as_array_mut().unwrap().push(second);
    s.data["slides"][&child]["group"] = V::Null;
    s.data["slides"][&child]["notes"] = json!("Offer water");
    let layout = s.layout().to_owned();
    s.order().remove(1);
    s.order()[0]["children"][&child] = json!({"disabled":true,"custom":42});
    s.order()[0]["actions"] = json!({"custom":"keep"});
    let mut repeat = s.order()[0].clone();
    repeat["end"] = json!(true);
    s.order().insert(2, repeat);
    s.data["layouts"]["alternative"] = s.data["layouts"][&layout].clone();
    s.compile().unwrap();
    s
}
fn encode(s: &Show) -> String {
    Document::existing(s).unwrap().encode().unwrap()
}
#[test]
fn no_op_and_reordered_multi_group_show_are_lossless() {
    let s = fixture();
    let text = encode(&s);
    assert_eq!(
        text,
        "[Intro]\n[#1:fr]\nBienvenue\n[#2]\nOverview\n\nRefreshments\n\n[Break]\nDiscussion\n\n[Intro]\n[#1:fr]\nBienvenue\n[#2]\nOverview\n\nRefreshments\n\n[Closing]\nQuestions?"
    );
    let mut checked = review(Some(&s), s.name(), &text).unwrap().show;
    assert_eq!(checked.data, s.data);
    let original = checked.order().clone();
    let rearranged = format!(
        "[Closing]\nQuestions?\n\n{}",
        text.split("\n\n[Closing]").next().unwrap()
    );
    let mut moved = review(Some(&s), s.name(), &rearranged).unwrap().show;
    assert_eq!(
        moved.order(),
        &[
            original[3].clone(),
            original[0].clone(),
            original[1].clone(),
            original[2].clone()
        ]
    );
    assert_eq!(moved.data["slides"], s.data["slides"]);
    assert_eq!(
        moved.data["layouts"]["alternative"],
        s.data["layouts"]["alternative"]
    );
}
#[test]
fn shared_edits_preserve_child_options_styles_and_untouched_alternate_layouts() {
    let s = fixture();
    let text = encode(&s).replace("Overview", "Overviews");
    let mut edited = review(Some(&s), s.name(), &text).unwrap().show;
    let key = edited.cues[0].id.clone();
    let child = edited.cues[1].id.clone();
    assert_ne!(key, s.cues[0].id);
    assert_eq!(key, edited.cues[3].id);
    assert!(edited.cues[1].disabled && edited.cues[4].disabled);
    let slide = &edited.data["slides"][&key];
    assert_eq!(slide["children"][0][1]["future"], true);
    assert_eq!(slide["items"][0]["lines"][0]["text"][1]["special"], 42);
    assert_eq!(slide["items"][1]["type"], "shape");
    assert_eq!(slide["items"][2]["language"], "fr");
    assert_eq!(slide["notes"], "Private agenda");
    assert_eq!(edited.order()[2]["children"][&child]["custom"], 42);
    assert_eq!(edited.order()[2]["end"], true);
    assert!(edited.order()[0]["end"].is_null());
    assert_eq!(edited.order()[0]["actions"]["custom"], "keep");
    edited.data["settings"]["activeLayout"] = json!("alternative");
    edited.compile().unwrap();
    assert_eq!(encode(&edited), encode(&s));
}
#[test]
fn divergent_repeat_keeps_per_occurrence_options() {
    let s = fixture();
    let text = encode(&s).replacen("Overview", "Morning", 1);
    let mut updated = review(Some(&s), s.name(), &text).unwrap().show;
    assert_ne!(updated.cues[0].id, updated.cues[3].id);
    assert!(updated.cues[0].text.contains("Morning"));
    assert_eq!(updated.cues[3].text, s.cues[3].text);
    assert_eq!(updated.order()[2]["end"], true);
}
#[test]
fn new_text_metadata_box_languages_notes_and_repeated_children() {
    let text = "Title: Town Hall\r\nAuthor: Zoë\r\nNotes: Service notes\r\n\r\n[V1]\r\nDoors open\r\n\r\nRoom 2\r\nx2\r\n\r\nOutro:\r\n[#1:de] Ende\r\n[#2:en] End\r\n---\r\nEnd gently";
    let r = review(None, "", text).unwrap();
    let s = &r.show;
    assert_eq!(s.name(), "Town Hall");
    assert_eq!(s.data["meta"]["author"], "Zoë");
    assert_eq!(s.data["layouts"][s.layout()]["notes"], "Service notes");
    assert_eq!(s.cues.len(), 5);
    assert_eq!(s.cues[0].group, "Verse 1");
    assert_eq!(s.cues[0].id, s.cues[2].id);
    assert!(s.cues[1].child && s.cues[3].child);
    assert_eq!(s.cues[4].notes.as_str(), "End gently");
    assert_eq!(
        s.data["slides"][&s.cues[4].id]["items"][1]["language"],
        "de"
    );
    assert_eq!(r.links, 1);
    let again = review(Some(s), s.name(), &encode(s)).unwrap();
    assert_eq!(again.show.data, s.data);
}
#[test]
fn auto_detects_repeated_sections_and_handles_utf16_anchors() {
    let s = review(
        None,
        "Breakouts",
        "First room\n\nCommon room\n\nNext room\n\nCommon room",
    )
    .unwrap()
    .show;
    assert_eq!(s.cues[1].group, "Chorus");
    assert_eq!(s.cues[1].id, s.cues[3].id);
    let s = review(None, "Guide", "[Intro]\n🌍 [C]Hello").unwrap().show;
    let line = &s.data["slides"][&s.cues[0].id]["items"][0]["lines"][0];
    assert_eq!(line["chords"][0]["pos"], 3);
    assert_eq!(s.cues[0].text.as_str(), "🌍 Hello");
    assert_eq!(encode(&s), "[Intro]\n🌍 [C]Hello");
}
#[test]
fn private_graphics_escaped_literals_and_empty_lines_survive() {
    let mut s = Show::new(
        "Meeting",
        &[("#1", "[Reminder]\n\nx2\n---"), ("Closing", "")],
    );
    let id = s.cues[1].id.clone();
    s.data["slides"][&id]["items"] = json!([{"type":"clock","settings":{"format":"hh:mm"}}]);
    s.compile().unwrap();
    let raw = encode(&s);
    assert!(raw.contains("[#0]"));
    let r = review(Some(&s), "Meeting", &raw).unwrap();
    assert_eq!(s.data, r.show.data);
    let mut s = s;
    s.data["slides"][&id]["locked"] = json!(true);
    assert!(review(Some(&s), "Meeting", &raw).is_err());
}
#[test]
fn reject_bad_edits_without_silent_loss() {
    let s = fixture();
    let orig = encode(&s);
    assert!(review(Some(&s), "Workshop", "").is_err());
    assert!(review(Some(&s), "Workshop", &orig.replace("[#2]\nOverview", "")).is_err());
    assert!(review(None, "Test", "[Intro]\n[#99] Missing").is_err());
    assert!(review(None, "Test", "[Intro]\n[Unclosed").is_err());
    assert!(replace_all(&"a".repeat(70000), "a", &"b".repeat(100)).is_err());
}
impl Desk {
    pub(crate) fn quick_ready(&self) -> bool {
        self.quick.as_ref().is_none_or(|d| !d.busy)
    }
    pub(crate) fn exercise_quick_edit(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::Cmd::Quick as Q;
        match step {
            0 => {
                self.handle(Q(Action::Open(true)), w, cx);
                let d = self.quick.as_ref().unwrap();
                d.title.update(cx, |f, cx| f.set_value("Briefing", w, cx));
                d.body.update(cx, |f, cx| {
                    f.set_value(
                        "[Intro]\nWelcome\n\nSecond page\nx2\n\n[Outro]\nQuestions?",
                        w,
                        cx,
                    )
                });
                assert!(self.check_quick_edit(cx).is_err());
            }
            1 => self.handle(Q(Action::Review), w, cx),
            2 => {
                self.handle(Q(Action::Apply(false)), w, cx);
                assert_eq!(self.show().name(), "Briefing", "{}", self.status);
                assert_eq!(self.show().cues.len(), 5);
                assert_eq!(self.show().cues[0].id, self.show().cues[2].id);
            }
            3 => {
                self.handle(Q(Action::Open(false)), w, cx);
                let d = self.quick.as_ref().unwrap();
                d.find.update(cx, |f, cx| f.set_value("Welcome", w, cx));
                d.replace
                    .update(cx, |f, cx| f.set_value("Beginning", w, cx));
                self.handle(Q(Action::Replace), w, cx);
                self.handle(Q(Action::Review), w, cx);
            }
            4 => {
                self.handle(Q(Action::Apply(false)), w, cx);
                assert_eq!(
                    self.show().cues[2].text.as_str(),
                    "Beginning",
                    "{}",
                    self.status
                );
                assert_eq!(self.show().cues[0].id, self.show().cues[2].id);
            }
            5 => {
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.show().cues[0].text.as_str(), "Welcome");
            }
            6 => {
                self.handle(Cmd::Undo(true), w, cx);
                assert_eq!(self.show().cues[0].text.as_str(), "Beginning");
            }
            7 => {
                self.handle(Q(Action::Open(false)), w, cx);
                self.handle(Q(Action::Discard), w, cx);
                assert!(self.quick.is_none());
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn translation_edit_updates_only_the_selected_text_box() {
    let s = fixture();
    let mut doc = Document::existing(&s).unwrap();
    let text = doc.project_box(2).encode().unwrap();
    assert!(!text.contains("Bienvenue"));
    assert!(text.contains("[#0]"));
    let edited = syntax::parse(&text.replace("Overview", "Plan"), false).unwrap();
    doc.update_box(2, edited).unwrap();
    let updated = review(Some(&s), s.name(), &doc.encode().unwrap()).unwrap();
    assert_eq!(
        encode(&updated.show),
        encode(&s).replace("Overview", "Plan")
    );
}
#[test]
fn catches_style_expansion_before_allocating_repeated_styles() {
    let mut s = Show::new("Large style", &[("Intro", "Details")]);
    let key = &s.cues[0].id;
    s.data["slides"][key]["items"][0]["lines"][0]["text"][0]["style"] =
        json!(" ".repeat(128 * 1024));
    let raw = format!("[Intro]\nDetails{}", "\nMore".repeat(500));
    assert!(review(Some(&s), s.name(), &raw).is_err());
}
