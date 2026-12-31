use super::{
    Action, Card, MAX_ITEMS, Project, Show, text_item,
    tray::{change, link, save_editor},
};
use crate::Screen;
use serde_json::{Value as V, json};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

fn fixture() -> Card {
    Card::read("lower-third".into(),json!({
        "version":42,
        "overlay":{
            "name":"Announcements","color":"#9e7bff","category":"utility",
            "items":[
                {"type":"text","style":"left:0px;width:640px;height:138px;top:22px;custom:keep;",
                 "lines":[{"align":"","text":[
                     {"value":"Doors","style":"font-size:40px;color:#ffffff;"},
                     {"value":" open","style":"font-size:54px;color:#ff0000;","opaque":71}]}]},
                {"type":"clock","id":"c","clock":{"type":"analog","seconds":true},"style":"left:200px;width:100px;height:100px;top:20px;"}
            ],
            "displayDuration":2.5,"placeUnderSlide":true,
            "actions":[{"type":"unknown"}],"future":{"order":[2,1]}
        }
    })).unwrap()
}

#[test]
fn activation_toggle_clear_expiry_and_independent_output_snapshot() {
    let mut screen = Screen::default();
    let clock = fixture();
    let (pinned, _) = change(&Card::message("Pinned").unwrap(), 0, "Pinned", Action::Lock).unwrap();
    let now = Instant::now();
    screen.set_overlay(&pinned, true, now).unwrap();
    screen.set_overlay(&clock, true, now).unwrap();
    assert_eq!(screen.overlay, "Pinned\nDoors open");
    assert!(screen.overlay_layers.ticking());
    assert!(clock.under());
    let mut filtered = screen.clone();
    filtered.clear_overlays(true);
    assert!(filtered.overlay_layers.empty() && filtered.overlay.is_empty());
    assert!(screen.overlay_layers.contains("lower-third"));
    let snapshot = screen.clone();
    screen.clear_overlays(false);
    assert_eq!(screen.overlay, "Pinned");
    assert!(!screen.overlay_layers.ticking());
    screen.set_overlay(&clock, false, now).unwrap();
    screen
        .set_overlay(&clock, false, now + Duration::from_secs(1))
        .unwrap();
    assert!(!screen.expire_overlays(now + Duration::from_millis(3499)));
    assert!(screen.expire_overlays(now + Duration::from_millis(3500)));
    assert_eq!(screen.overlay, "Pinned");
    screen.set_overlay(&pinned, true, now).unwrap();
    assert!(screen.overlay_layers.empty());
    assert_eq!(snapshot.overlay, "Pinned\nDoors open");
}

#[test]
fn visual_edits_preserve_metadata_and_live_snapshot() {
    let card = fixture();
    let mut live = Screen::default();
    live.set_overlay(&card, true, Instant::now()).unwrap();
    let (next, _) = change(&card, 0, "Doors opened", Action::Position("Bottom")).unwrap();
    let (next, _) = change(&next, 0, "Doors opened", Action::Bold).unwrap();
    let (next, index) = change(&next, 0, "Doors opened", Action::Raise).unwrap();
    assert_eq!(index, 1);
    let (next, index) = change(&next, index, "Doors opened", Action::Append).unwrap();
    assert_eq!(index, 2);
    let (next, index) = change(&next, index, "Third item", Action::Remove).unwrap();
    assert_eq!(index, 1);
    let next = save_editor(&next, " Evening ", "0").unwrap();
    assert_eq!(next.name(), "Evening");
    assert_eq!(next.cue.text.as_str(), "Doors opened");
    assert!(next.duration().is_none());
    let changed = &next.source()["items"][1];
    assert_eq!(changed["lines"][0]["text"][1]["opaque"], 71);
    assert!(changed["style"].as_str().unwrap().contains("custom:keep;"));
    assert_eq!(next.cue.layers[1].bounds[1], 902.);
    assert!(next.cue.layers[1].bold);
    assert_eq!(next.source()["actions"], card.source()["actions"]);
    assert_eq!(next.source()["future"], card.source()["future"]);
    assert_eq!(next.source()["items"][0], card.source()["items"][1]);
    assert_eq!(live.overlay, "Doors open");
    assert_eq!(next.key, card.key);
    assert_ne!(next.document, card.document);
}

#[test]
fn old_messages_and_native_projects_roundtrip_with_slide_links() {
    let mut doc = serde_json::to_value(Project::empty()).unwrap();
    doc["overlays"] = json!(["Intro", "Close"]);
    let mut p: Project = serde_json::from_value(doc).unwrap();
    for s in &mut p.shows {
        Arc::make_mut(s).compile().unwrap();
    }
    assert_eq!(p.overlays[1].cue.text.as_str(), "Close");
    p.overlays.push(fixture());
    let key = "lower-third";
    assert!(link(Arc::make_mut(&mut p.shows[0]), 0, key).unwrap());
    assert!(p.referenced(key));
    let stored = serde_json::to_vec(&p).unwrap();
    let copy: Project = serde_json::from_slice(&stored).unwrap();
    assert_eq!(copy.overlays[2].document, p.overlays[2].document);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("service.project");
    fs::write(&file, p.interchange().unwrap()).unwrap();
    let mut loaded = Project::from_export(&file).unwrap();
    let overlay = loaded.overlays.iter().find(|o| o.key == key).unwrap();
    assert_eq!(overlay.source(), p.overlays[2].source());
    assert!(loaded.referenced(key));
    assert!(!link(Arc::make_mut(&mut loaded.shows[0]), 0, key).unwrap());
    assert!(!loaded.referenced(key));
}

#[test]
fn packed_overlay_media_relinks_and_invalid_archive_rolls_back() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("lower third.jpg");
    let data = b"\xff\xd8\xffoverlay fixture";
    fs::write(&source, data).unwrap();
    let card = Card::read(
        "logo".into(),
        json!({"overlay":{"name":"Brand","items":[
            {"type":"image","src":source,"style":"width:120px;height:36px;"},
            text_item("Welcome")
        ]}}),
    )
    .unwrap();
    let out = tmp.path().join("brand.fsoverlay");
    let imports = tmp.path().join("imports");
    card.export(&out, true).unwrap();
    let bytes = fs::read(&out).unwrap();
    assert!(
        bytes
            .windows("lower third.jpg".len())
            .any(|w| w == b"lower third.jpg")
    );
    let imported = Card::import(&out, &imports).unwrap();
    let linked = imported.cue.layers[0].image.as_ref().unwrap();
    assert!(linked.starts_with(&imports));
    assert_eq!(fs::read(linked).unwrap(), data);
    assert_eq!(imported.cue.text.as_str(), "Welcome");
    let broken = tmp.path().join("bad.fsoverlay");
    fs::write(&broken, &bytes[..bytes.len() / 2]).unwrap();
    assert!(Card::import(&broken, &imports).is_err());
    assert_eq!(fs::read_dir(&imports).unwrap().count(), 1);
}

#[test]
fn plain_overlay_preserves_unknown_attributes_and_rejects_bad_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("clock.fsoverlay");
    let a = fixture();
    a.export(&out, false).unwrap();
    let b = Card::import(&out, tmp.path()).unwrap();
    assert_eq!(a.document, b.document);
    assert!(b.unsupported > 0);
    assert!(Card::read("invalid".into(), json!({"items":[null]})).is_err());
    assert!(Card::read("large".into(), json!({"items":vec![json!({});MAX_ITEMS+1]})).is_err());
    for duration in ["NaN", "-1", "inf", "86401"] {
        assert!(save_editor(&a, "Test", duration).is_err());
    }
    let mut locked = (*a.document).clone();
    locked["overlay"]["items"][0]["locked"] = json!(true);
    let locked = Card::read("locked".into(), locked).unwrap();
    assert!(change(&locked, 0, "changed", Action::Save).is_err());
    assert!(change(&locked, 0, "Doors open", Action::Remove).is_err());
    assert!(change(&locked, 0, "Doors open", Action::Next).is_ok());
}

#[test]
fn capture_keeps_text_and_table_without_baking_in_background() {
    let show = crate::table::delimited("Plan", "Name,Time\nOpen,10\nClose,11", ',').unwrap();
    let card = Card::capture(&show, &show.cues[0]).unwrap();
    assert_eq!(card.cue.text, show.cues[0].text);
    assert!(crate::table::is_layer(&card.cue.layers[0]));
    assert_eq!(
        card.source()["items"],
        show.data["slides"][&show.cues[0].id]["items"]
    );
    let mut show = Show::new("Locked", &[("Test", "A")]);
    show.data["locked"] = V::Bool(true);
    assert!(link(&mut show, 0, &card.key).is_err());
}

impl crate::Desk {
    #[allow(dead_code)]
    pub(crate) fn exercise_overlays(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::Cmd::{AddOverlay, Clear, Drawer, Lock, Overlay, OverlayTool, Page};
        match step {
            0 => {
                self.handle(Page("Show"), w, cx);
                self.handle(Clear("All"), w, cx);
                self.handle(Drawer("Overlays"), w, cx);
                self.overlay
                    .update(cx, |f, cx| f.set_value("Please take a seat", w, cx));
                self.handle(AddOverlay, w, cx);
                let i = self.project().overlays.len() - 1;
                assert_eq!(self.project().overlays[i].name(), "Please take a seat");
                self.handle(OverlayTool(Action::Edit(i)), w, cx);
                assert!(self.overlay_editor.is_some());
            }
            1 => {
                let editor = self.overlay_editor.as_ref().unwrap();
                editor
                    .text
                    .update(cx, |f, cx| f.set_value("Doors open at 6", w, cx));
                editor
                    .duration
                    .update(cx, |f, cx| f.set_value("120", w, cx));
                self.handle(OverlayTool(Action::Bold), w, cx);
                self.handle(OverlayTool(Action::Under), w, cx);
                self.handle(OverlayTool(Action::Lock), w, cx);
                self.handle(OverlayTool(Action::Append), w, cx);
                self.overlay_editor
                    .as_ref()
                    .unwrap()
                    .text
                    .update(cx, |f, cx| f.set_value("Welcome!", w, cx));
                self.handle(OverlayTool(Action::Position("Top")), w, cx);
            }
            2 => {
                self.handle(OverlayTool(Action::Save), w, cx);
                assert!(self.overlay_editor.is_none(), "{}", self.status);
                let i = self.project().overlays.len() - 1;
                let card = &self.project().overlays[i];
                assert!(card.locked() && card.under());
                assert_eq!(card.cue.layers.len(), 2);
                assert_eq!(card.cue.layers[1].bounds[1], 40.);
                self.handle(Overlay(i), w, cx);
                assert_eq!(self.screen.overlay, "Doors open at 6\nWelcome!");
                self.handle(Overlay(0), w, cx);
                assert!(
                    self.screen
                        .overlay
                        .starts_with("Doors open at 6\nWelcome!\n")
                );
            }
            3 => {
                self.handle(Clear("Overlays"), w, cx);
                assert_eq!(self.screen.overlay, "Doors open at 6\nWelcome!");
                self.handle(Lock, w, cx);
                self.handle(OverlayTool(Action::ClearAll), w, cx);
                assert!(!self.screen.overlay_layers.empty());
                self.handle(Lock, w, cx);
                assert!(
                    self.screen
                        .expire_overlays(Instant::now() + Duration::from_secs(121))
                );
                assert!(self.screen.overlay_layers.empty());
                self.writer.flush().unwrap();
                let saved = Project::read(&crate::home().join("session.json")).unwrap();
                assert_eq!(
                    saved.overlays.last().unwrap().cue.text.as_str(),
                    "Doors open at 6\nWelcome!"
                );
            }
            4 => {
                let i = self.project().overlays.len() - 1;
                self.handle(OverlayTool(Action::Edit(i)), w, cx);
                self.handle(OverlayTool(Action::Delete), w, cx);
                assert_eq!(self.project().overlays.len(), i, "{}", self.status);
                self.handle(Drawer("Overlays"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn overlay_delays_have_independent_clocks_and_stage_text_is_bounded() {
    let mut screen = Screen::default();
    let mut label = text_item("Late title");
    label["actions"] = json!({"showTimer":0.2,"transition":{"type":"crossfade","duration":400}});
    let card = Card::read("timed".into(), json!({"items":[label]})).unwrap();
    let now = Instant::now();
    let started = now.checked_sub(Duration::from_secs(2)).unwrap();
    screen.set_overlay(&card, true, started).unwrap();
    assert!(screen.expire_overlays(now));
    assert!(!screen.expire_overlays(now));
    assert_eq!(screen.overlay, "Late title");
    let message = "💡".repeat(16 * 1024);
    let wide = Card::message(&message).unwrap();
    screen.set_overlay(&wide, true, now).unwrap();
    assert!(screen.overlay.ends_with('…'));
    assert!(screen.overlay.len() <= 65540);
    assert_eq!(wide.cue.text.as_str(), message);
}
