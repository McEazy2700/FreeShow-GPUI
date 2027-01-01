use super::{A, Change, Chord, Map, Pending, Preset};
use crate::{Cmd::Page, Desk};
use gpui::{Context, KeyDownEvent, Keystroke, Window};

fn key(s: &str) -> Keystroke {
    Keystroke::parse(s).unwrap()
}
fn chord(s: &str) -> Chord {
    Chord::from_key(&key(s)).unwrap()
}
fn defaults() -> Map {
    Map::defaults(Preset::FreeShow)
}
fn command(map: &Map, k: &str) -> Option<A> {
    map.lookup(&key(k), true, false)
}

#[test]
fn upstream_presenter_and_drawer_bindings_are_unambiguous() {
    let map = defaults();
    map.validate().unwrap();
    Map::defaults(Preset::Legacy).validate().unwrap();
    for (k, a) in [
        ("f1", A::Background),
        ("f2", A::Text),
        ("f3", A::Overlays),
        ("f4", A::Audio),
        ("f5", A::Next),
        ("space", A::Next),
        ("pageup", A::Previous),
        (".", A::Clear),
        ("ctrl-o", A::Audience),
        ("ctrl-t", A::TogglePanels),
        ("ctrl-m", A::MuteMain),
        ("ctrl-shift-f", A::FocusMode),
        ("ctrl-alt-i", A::ImportClipboard),
        ("alt-enter", A::SplitSlide),
        ("ctrl-shift-o", A::Stage),
        ("ctrl-shift-z", A::Redo),
        ("ctrl-3", A::AudioDrawer),
        ("ctrl-6", A::ScriptureDrawer),
        ("ctrl-7", A::CalendarDrawer),
        ("ctrl-9", A::PlayerDrawer),
        ("ctrl-0", A::LiveDrawer),
        ("ctrl-shift-e", A::EffectsDrawer),
        ("ctrl-8", A::FunctionsDrawer),
        ("2", A::Edit),
        ("ctrl-shift-/", A::Shortcuts),
        ("ctrl-?", A::Shortcuts),
        ("ctrl-g", A::Find),
    ] {
        assert_eq!(command(&map, k), Some(a), "{k}");
    }
    assert_eq!(command(&map, "ctrl-f5"), None);
    assert_eq!(command(&map, "shift-right"), None);
    assert_eq!(command(&map, "period"), Some(A::Clear));
}
#[test]
fn protected_keys_and_modifier_only_chords_cannot_be_bound() {
    for s in [
        "escape",
        "tab",
        "control",
        "shift",
        "alt",
        "fn",
        "alt-f4",
        "ctrl-alt-delete",
        "ctrl-alt-x",
        "ctrl-alt-shift-i",
        "ctrl-f4",
        "ctrl-q",
        "ctrl-w",
        "f25",
        "unknown",
    ] {
        assert!(Chord::from_key(&key(s)).is_err(), "{s}");
    }
    assert_eq!(chord("shift-?"), chord("shift-/"));
    assert_ne!(chord("ctrl-y"), chord("ctrl-shift-y"));
}
#[test]
fn editor_shortcuts_and_held_toggles_do_not_reach_the_presenter() {
    let m = defaults();
    for s in [
        "right",
        "space",
        "enter",
        "backspace",
        "l",
        "f4",
        "ctrl-z",
        "ctrl-y",
        "ctrl-d",
        "ctrl-o",
        "ctrl-n",
        "ctrl-6",
        "2",
    ] {
        assert_eq!(m.lookup(&key(s), false, false), None, "{s}");
    }
    assert_eq!(m.lookup(&key("ctrl-s"), false, false), Some(A::Save));
    let (m, _) = m.edit(A::Save, Some(0), Some(chord("s"))).unwrap();
    assert_eq!(m.lookup(&key("s"), false, false), None);
    for s in [
        "l", "ctrl-n", "ctrl-o", "ctrl-z", "2", "f1", "f2", "f4", ".",
    ] {
        assert_eq!(m.lookup(&key(s), true, true), None, "{s}");
    }
    assert_eq!(m.lookup(&key("right"), true, true), Some(A::Next));
}
#[test]
fn conflict_preview_is_non_mutating_and_transfers_only_the_requested_chord() {
    let m = defaults();
    let (preview, conflicts) = m.edit(A::Previous, Some(0), Some(chord("f5"))).unwrap();
    assert_eq!(conflicts, [A::Next]);
    assert_eq!(command(&m, "f5"), Some(A::Next));
    assert_eq!(command(&preview, "f5"), Some(A::Previous));
    assert_eq!(command(&preview, "space"), Some(A::Next));
    assert_eq!(command(&preview, "left"), None);
    let (revert, conflicts) = preview.edit(A::Next, None, None).unwrap();
    assert_eq!(conflicts, [A::Previous]);
    assert_eq!(command(&revert, "f5"), Some(A::Next));
    assert_eq!(command(&revert, "pageup"), Some(A::Previous));
    let (removed, _) = revert.edit(A::Previous, Some(0), None).unwrap();
    assert!(removed.keys(A::Previous).is_empty());
}
#[test]
fn rejects_duplicate_bindings_bad_slots_and_excessive_shortcuts() {
    let m = defaults();
    assert!(m.edit(A::Next, None, Some(chord("space"))).is_err());
    assert!(m.edit(A::Next, Some(99), None).is_err());
    let (m, _) = m.edit(A::Next, None, Some(chord("j"))).unwrap();
    assert!(m.edit(A::Next, None, Some(chord("k"))).is_err());
}
#[test]
fn remembers_initial_preset_and_user_assignments_across_session_creation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let m = Map::load(&path, false).unwrap();
    assert_eq!(m, defaults());
    assert_eq!(Map::load(&path, true).unwrap(), m);
    let old = dir.path().join("old.json");
    let legacy = Map::load(&old, true).unwrap();
    assert_eq!(command(&legacy, "f1"), Some(A::Clear));
    assert_eq!(command(&legacy, "f5"), Some(A::Audience));
    for key in ["f2", "f3", "f4", "2", "ctrl-3"] {
        assert_eq!(command(&legacy, key), None);
    }
    let (custom, _) = legacy.edit(A::Next, Some(1), Some(chord("alt-j"))).unwrap();
    custom.write(&old).unwrap();
    assert_eq!(Map::load(&old, false).unwrap(), custom);
}
#[test]
fn malformed_and_conflicting_preferences_are_never_silently_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bindings.json");
    let mut bad = serde_json::to_value(defaults()).unwrap();
    bad["bindings"]["previous"] = bad["bindings"]["next"].clone();
    for bytes in [
        serde_json::to_vec(&bad).unwrap(),
        b"not json".to_vec(),
        vec![0; 65537],
    ] {
        std::fs::write(&path, &bytes).unwrap();
        assert!(Map::load(&path, true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

impl Desk {
    pub(crate) fn shortcuts_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let original = self.shortcuts.map.clone();
        let locked = self.locked;
        let event = |k: &str| KeyDownEvent {
            keystroke: key(k),
            is_held: false,
        };
        self.handle(Page("Shortcuts"), w, cx);
        self.shortcuts
            .change(Change::Listen(A::Lock, None))
            .unwrap();
        self.shortcut_key(&event("right"), w, cx);
        assert!(matches!(self.shortcuts.pending, Some(Pending::Confirm(..))));
        self.shortcut_key(&event("escape"), w, cx);
        assert_eq!(self.shortcuts.map, original);
        self.shortcuts
            .change(Change::Listen(A::Lock, None))
            .unwrap();
        self.shortcut_key(&event("alt-j"), w, cx);
        assert_eq!(command(&self.shortcuts.map, "alt-j"), Some(A::Lock));
        self.shortcut_key(&event("alt-j"), w, cx);
        assert_eq!(self.locked, locked);
        self.handle(Page("Show"), w, cx);
        self.shortcut_key(&event("alt-j"), w, cx);
        assert_ne!(self.locked, locked);
        self.shortcut_key(&event("alt-j"), w, cx);
        assert_eq!(self.locked, locked);
        self.shortcuts.query.update(cx, |f, cx| f.focus(w, cx));
        self.shortcut_key(&event("l"), w, cx);
        assert_eq!(self.locked, locked);
        self.shortcut_key(&event("escape"), w, cx);
        assert!(self.focus.is_focused(w));
        self.shortcuts.install(defaults()).unwrap();
        let panes = self.prefs.panes;
        let live = self.screen.position.clone();
        self.handle(crate::Cmd::Drawer("Shows"), w, cx);
        self.shortcut_key(&event("ctrl-t"), w, cx);
        assert_eq!(self.panels_hidden, Some("Shows"));
        assert!(self.drawer.is_empty());
        self.shortcut_key(&event("ctrl-t"), w, cx);
        assert_eq!(self.drawer, "Shows");
        assert!(self.panels_hidden.is_none());
        self.handle(crate::Cmd::Drawer("Shows"), w, cx);
        self.shortcut_key(&event("ctrl-t"), w, cx);
        assert_eq!(self.panels_hidden, Some(""));
        self.shortcut_key(&event("escape"), w, cx);
        assert!(self.panels_hidden.is_none() && self.drawer.is_empty());
        assert_eq!(self.prefs.panes, panes);
        assert_eq!(self.screen.position, live);
        self.shortcuts.install(original).unwrap();
    }
}

#[test]
fn new_desk_shortcuts_keep_an_operators_existing_bindings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("map.json");
    let (map, _) = defaults()
        .edit(A::Help, None, Some(chord("ctrl-t")))
        .unwrap();
    let mut previous = serde_json::to_value(&map).unwrap();
    for key in [
        "toggle_panels",
        "import_clipboard",
        "split_slide",
        "focus_mode",
        "mute_main",
    ] {
        previous["bindings"].as_object_mut().unwrap().remove(key);
    }
    std::fs::write(&path, serde_json::to_vec(&previous).unwrap()).unwrap();
    let loaded = Map::load(&path, true).unwrap();
    assert_eq!(command(&loaded, "ctrl-t"), Some(A::Help));
    assert_eq!(command(&loaded, "ctrl-m"), Some(A::MuteMain));
    for k in [
        "ctrl-t",
        "ctrl-shift-f",
        "ctrl-alt-i",
        "ctrl-m",
        "alt-enter",
    ] {
        assert!(defaults().lookup(&key(k), false, false).is_none());
        assert!(defaults().lookup(&key(k), true, true).is_none());
    }
}
