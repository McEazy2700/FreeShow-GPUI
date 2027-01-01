use super::{Button, model::*};
use crate::{Cmd::*, Desk, json};
use gpui::{Context, Window};

#[test]
fn upstream_playlist_and_independent_cue_ranges_survive_json() {
    let value = json!({"name":"Service","songs":["same.wav","same.wav"],"volume":0.7,"loop":false,"crossfade":2.5,"extraField":{"key":42}});
    let mut list: Playlist = serde_json::from_value(value).unwrap();
    list.prepare().unwrap();
    assert!(list.auto_next && !list.looping);
    assert_eq!(list.level(), 70);
    assert_eq!(list.cross_ms(), 2500);
    list.gpui_cues[1].start_ms = 3600;
    list.shift(1, -1).unwrap();
    assert_eq!(list.gpui_cues[0].start_ms, 3600);
    assert_eq!(list.gpui_cues[1].start_ms, 0);
    let raw = serde_json::to_value(&list).unwrap();
    assert_eq!(raw["extraField"]["key"], 42);
    assert_eq!(raw["gpuiCues"][0]["startMs"], 3600);
}
#[test]
fn times_search_and_invalid_edits() {
    for ms in [0, 15, 2350, 60_000, 86_400_000] {
        assert_eq!(millis(&seconds(ms)).unwrap(), ms);
    }
    for s in ["NaN", "inf", "-1", "89000"] {
        assert!(millis(s).is_err());
    }
    assert!(matches(
        std::path::Path::new("/music/Résumé.wav"),
        "",
        "résumé"
    ));
    assert!(matches(
        std::path::Path::new("intro.wav"),
        "House Lights",
        "lights"
    ));
    assert!(
        Cue {
            start_ms: 35,
            end_ms: Some(35),
            ..Default::default()
        }
        .validate()
        .is_err()
    );
    assert!(
        Cue {
            fade_in_ms: 61000,
            ..Default::default()
        }
        .validate()
        .is_err()
    );
}
impl Desk {
    pub(crate) fn playlists_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        self.exercise_stream_reviews(w, cx);
        self.handle(Page("Playlists"), w, cx);
        let original = self.selection.project.audio.clone();
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("synthetic.wav");
        self.write_effects_fixture(&source);
        self.selection.project.audio = vec![source];
        self.playlist_action(Button::New, w, cx).unwrap();
        self.playlist_action(Button::Append(0), w, cx).unwrap();
        self.playlist_action(Button::Duplicate(0), w, cx).unwrap();
        self.exercise_playlist_browser(w, cx);
        self.exercise_cue_effects(w, cx);
        self.playlist_action(Button::Select(1), w, cx).unwrap();
        self.audio
            .start
            .update(cx, |f, cx| f.set_value("1.25", w, cx));
        self.playlist_action(Button::Update, w, cx).unwrap();
        let stored = super::read().unwrap();
        assert_eq!(stored[&self.audio.key].gpui_cues[1].start_ms, 1250);
        self.handle(Lock, w, cx);
        assert!(self.playlist_action(Button::Play(None), w, cx).is_err());
        assert!(!self.player.1.running());
        self.handle(Lock, w, cx);
        self.playlist_action(Button::Delete, w, cx).unwrap();
        self.playlist_action(Button::Delete, w, cx).unwrap();
        self.selection.project.audio = original;
        self.handle(Page("Show"), w, cx);
    }
}
