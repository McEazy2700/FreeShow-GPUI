use super::*;
use crate::{Cmd, show::save_json};
use tempfile::tempdir;

fn fixture() -> V {
    json!({"scenes":{"a":{"name":"Title","future":101,"action":"launch","content":{"overlays":["title","info"],"hiddenOverlays":["info"],"style":"s","opacity":0.9}}},"styles":{"s":{"layers":["slide"],"name":"Captions","aspectRatio":{"width":16,"height":9}}},"cloudSyncData":{"token":"do-not-copy"}})
}
#[test]
fn imports_adjacent_overlays_and_only_scene_data() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings_synced.json");
    save_json(&path, &fixture()).unwrap();
    let title = Card::message("Title").unwrap();
    let info = Card::message("Doors open").unwrap();
    save_json(
        &dir.path().join("overlays.json"),
        &json!({"title":title.source(),"info":info.source(),"unused":{"bad":true}}),
    )
    .unwrap();
    let mut book = Book::load(&path).unwrap();
    assert_eq!(book.overlays.len(), 2);
    let s = book.scenes.get_mut("a").unwrap();
    s.layer(0, 1).unwrap();
    s.layer(0, 0).unwrap();
    assert_eq!(s.content.overlays, ["info", "title"]);
    assert!(s.content.hidden_overlays.is_empty());
    s.layer(1, 0).unwrap();
    let out = dir.path().join("saved.json");
    let b = book.bytes().unwrap();
    assert!(!String::from_utf8_lossy(&b).contains("do-not-copy"));
    crate::show::save(&out, &b).unwrap();
    let other = Book::load(&out).unwrap();
    let v: V = serde_json::from_slice(&other.bytes().unwrap()).unwrap();
    assert_eq!(
        v["scenes"]["a"]["content"]["hiddenOverlays"],
        json!(["title"])
    );
    assert_eq!(v["scenes"]["a"]["content"]["opacity"], 0.9);
    assert_eq!(v["scenes"]["a"]["future"], 101);
    assert_eq!(v["scenes"]["a"]["action"], "launch");
    assert_eq!(v["styles"], fixture()["styles"]);
    assert_eq!(other.overlays["info"].name(), "Doors open");
}
#[test]
fn duplicate_import_ids_remap_references_without_replacing_existing_scenes() {
    let dir = tempdir().unwrap();
    let mut a = fixture();
    let mut b = fixture();
    a["overlays"] = json!({"info":Card::message("First").unwrap().source()});
    b["overlays"] = json!({"info":Card::message("Second").unwrap().source()});
    b["styles"]["s"]["name"] = json!("Changed");
    let p = dir.path().join("a.json");
    let q = dir.path().join("b.json");
    save_json(&p, &a).unwrap();
    save_json(&q, &b).unwrap();
    let mut book = Book::load(&p).unwrap();
    book.merge(Book::load(&q).unwrap()).unwrap();
    assert_eq!(book.scenes.len(), 2);
    assert_eq!(book.overlays["info"].name(), "First");
    let (_, s) = book.scenes.iter().find(|(k, _)| k.as_str() != "a").unwrap();
    let key = &s.content.overlays[1];
    assert_eq!(s.content.hidden_overlays[0], *key);
    assert_eq!(book.overlays[key].name(), "Second");
    assert_eq!(book.styles[&s.content.style]["name"], "Changed");
}
#[test]
fn malformed_or_oversized_inputs_are_rejected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.json");
    for v in [
        json!({"scenes":[]}),
        json!({"scenes":{"id":{"content":{"overlays":["x","x"]}}}}),
        json!({"scenes":{"id":{"content":{"overlays":(0..65).map(|k|k.to_string()).collect::<Vec<_>>()}}}}),
        json!({"scenes":{"id":{"content":{"gpuiStyle":{"scale":0}}}}}),
    ] {
        save_json(&path, &v).unwrap();
        assert!(Book::load(&path).is_err());
    }
    std::fs::File::create(&path)
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();
    assert!(Book::load(&path).is_err());
}

impl Desk {
    pub(crate) fn exercise_scenes(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        use Action as A;
        use Cmd::{Page, Scene as S};
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Page("Show"), w, cx);
                self.handle(Cmd::Clear("All"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                self.overlay
                    .update(cx, |f, cx| f.set_value("Live scene overlay", w, cx));
                self.handle(Cmd::AddOverlay, w, cx);
                self.handle(Page("Scenes"), w, cx);
                self.handle(S(A::New), w, cx);
                let i = self.project().overlays.len() - 1;
                self.handle(S(A::Add(i)), w, cx);
                self.handle(S(A::Bind(0)), w, cx);
                self.handle(S(A::Take), w, cx);
                assert!(!self.screen.scenes.active());
                assert!(self.check_scene_draft(cx).is_err());
            }
            1 => {
                self.handle(S(A::Save), w, cx);
                assert!(self.check_scene_draft(cx).is_ok(), "{}", self.status);
                let key = Book::load(&path())
                    .unwrap()
                    .scenes
                    .keys()
                    .next()
                    .unwrap()
                    .clone();
                self.scenes = None;
                self.handle(Page("Scenes"), w, cx);
                let list = self
                    .api_request(&json!({"action":"get_scenes"}), w, cx)
                    .unwrap()
                    .unwrap();
                let first = &list["data"][0];
                assert_eq!(first["id"], key);
                assert_eq!(first["active"], false);
                let take = json!({"action":"start_scene","id":key});
                self.api_request(&take, w, cx).unwrap();
                assert_eq!(self.scene_for(0).overlay, "Live scene overlay");
                assert!(self.scenes.as_ref().unwrap().draft.is_none());
                assert!(
                    self.api_request(&json!({"action":"clear_scene","id":"stage"}), w, cx)
                        .is_err()
                );
                assert!(self.screen.scenes.active());
                self.api_request(
                    &json!({"action":"clear_scene","id":first["bindings"][0]}),
                    w,
                    cx,
                )
                .unwrap();
                self.handle(S(A::Cue(key)), w, cx);
                assert!(!self.screen.scenes.active());
                self.handle(Cmd::Lock, w, cx);
                assert!(self.api_request(&take, w, cx).is_err());
                self.handle(S(A::Take), w, cx);
                assert!(!self.screen.scenes.active());
                self.handle(Cmd::Lock, w, cx);
                self.handle(S(A::Take), w, cx);
                assert_eq!(
                    self.scene_for(0).overlay,
                    "Live scene overlay",
                    "{}",
                    self.status
                );
                assert!(self.scene_for(0).current.is_none());
                assert!(self.scene_for(1).current.is_some());
            }
            2 => {
                self.handle(S(A::Layer(0, 0)), w, cx);
                let state = self.scenes.as_ref().unwrap();
                let key = state.draft.as_ref().unwrap().key.clone();
                assert!(state.dirty(cx));
                assert!(
                    self.api_request(&json!({"action":"start_scene","id":key}), w, cx)
                        .is_err()
                );
                let state = self.scenes.as_ref().unwrap();
                assert!(state.dirty(cx));
                assert_eq!(state.draft.as_ref().unwrap().key, key);
                self.handle(S(A::Style(0)), w, cx);
                self.handle(S(A::Save), w, cx);
                assert_eq!(self.scene_for(0).overlay, "Live scene overlay");
                self.handle(S(A::Take), w, cx);
                assert!(self.scene_for(0).current.is_some());
                assert_eq!(self.scene_for(0).overlay, self.screen.overlay);
                self.handle(Cmd::Lock, w, cx);
                self.handle(S(A::Clear(None)), w, cx);
                self.handle(Cmd::Clear("All"), w, cx);
                assert!(self.screen.scenes.active());
                self.handle(Cmd::Lock, w, cx);
            }
            3 => {
                self.handle(S(A::Clear(Some(0))), w, cx);
                assert!(!self.screen.scenes.active());
                assert!(self.screen.current.is_some());
                self.handle(S(A::Media(true)), w, cx);
                self.handle(S(A::Save), w, cx);
                self.handle(S(A::Take), w, cx);
                assert!(!self.screen.scenes.active());
                assert!(!self.live.on_air());
            }
            4 => {
                self.handle(S(A::Media(false)), w, cx);
                self.handle(S(A::Layer(0, 0)), w, cx);
                self.handle(S(A::Program(false)), w, cx);
                self.handle(S(A::Save), w, cx);
                self.handle(S(A::Take), w, cx);
                assert!(!self.screen.scenes.motion(0, true));
                self.handle(S(A::Delete(false)), w, cx);
                assert!(!self.scenes.as_ref().unwrap().confirm);
            }
            5 => {
                self.handle(Cmd::Clear("All"), w, cx);
                assert!(!self.screen.scenes.active());
                self.handle(S(A::Delete(false)), w, cx);
            }
            6 => {
                self.handle(S(A::Delete(true)), w, cx);
                assert!(
                    Book::load(&path()).unwrap().scenes.is_empty(),
                    "{}",
                    self.status
                );
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}
