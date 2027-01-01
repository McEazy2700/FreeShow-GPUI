//! Local operator keymap. Project imports cannot install keyboard commands.
use anyhow::{Result, ensure};
use gpui::Keystroke;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) const MAX_KEYS: usize = 5;

macro_rules! catalog {
    ($($group:literal => {$($name:ident: $label:literal [$($key:literal),*]),* $(,)?})*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(rename_all="snake_case")]
        pub(super) enum Action { $($($name,)*)* }
        impl Action {
            pub(super) const ALL: &[Self] = &[$($(Self::$name,)*)*];
            pub(super) fn label(self)-> &'static str {
                match self {$($(Self::$name => $label,)*)*}
            }
            pub(super) fn section(self)-> &'static str {
                match self {$($(Self::$name => $group,)*)*}
            }
            fn defaults(self)-> &'static [&'static str] {
                match self {$($(Self::$name => &[$($key),*],)*)*}
            }
        }
    }
}
// FreeShow's presenter, main menu and drawer key order. Additional native
// commands remain assignable even if they have no upstream default.
catalog! {
    "Presenter" => {
        Next: "Next slide" ["right","space","pagedown","f5"],
        Previous: "Previous slide" ["left","pageup"],
        Above: "Slide above" ["up"],
        Below: "Slide below" ["down"],
        First: "First slide" ["home"],
        Last: "Last slide" ["end"],
        Take: "Present selected slide" ["enter"],
        Clear: "Clear all" ["."],
        Background: "Toggle background" ["f1"],
        Text: "Toggle slide text" ["f2","b"],
        Overlays: "Clear overlays" ["f3"],
        Audio: "Stop audio" ["f4"],
        Timer: "Clear timer" [],
        StartTimer: "Start timer" [],
        Loop: "Loop show" [],
        Lock: "Lock or unlock output" ["l"],
        Audience: "Toggle audience display" ["ctrl-o"],
        Stage: "Toggle stage display" ["ctrl-shift-o"],
        Fullscreen: "Full screen" ["f11"],
        TogglePanels: "Toggle panels" ["ctrl-t"],
        FocusMode: "Focus mode" ["ctrl-shift-f"],
        MuteMain: "Mute main audio" ["ctrl-m"],
    }
    "Project" => {
        Find: "Search" ["ctrl-f","ctrl-g"],
        Replace: "Find and replace" ["ctrl-h"],
        New: "New show" ["ctrl-n"],
        Import: "Import shows" ["ctrl-i"],
        ImportClipboard: "Import from clipboard" ["ctrl-alt-i"],
        SplitSlide: "Cut slide in half" ["alt-enter"],
        Save: "Save project or apply edits" ["ctrl-s"],
        Export: "Export project" ["ctrl-e"],
        NewProject: "New project" [],
        Open: "Open project" [],
        Packed: "Export portable project" [],
        Undo: "Undo" ["ctrl-z"],
        Redo: "Redo" ["ctrl-y","ctrl-shift-z"],
        Add: "Add slide" [],
        SelectSlides: "Select all slides" ["ctrl-a"],
        RemoveSelection: "Remove selected slides" ["delete"],
        CopySlide: "Copy slide" ["ctrl-c"],
        CutSlide: "Cut slide" ["ctrl-x"],
        PasteSlide: "Paste slide" ["ctrl-v"],
        Duplicate: "Duplicate slide" ["ctrl-d"],
        Disable: "Enable or disable slide" [],
        End: "Toggle end marker" [],
        Earlier: "Move slide earlier" [],
        Later: "Move slide later" [],
    }
    "Workspace" => {
        Show: "Show" ["1"],
        Edit: "Edit" ["2"],
        StagePage: "Stage designer" ["3"],
        Draw: "Draw" ["4"],
        Settings: "Settings" ["5"],
        ToggleEdit: "Toggle text editor" ["ctrl-shift-t"],
        CycleView: "Change slide view" ["ctrl-shift-v"],
        ZoomIn: "Zoom in" [],
        ZoomOut: "Zoom out" [],
        Shortcuts: "Keyboard shortcuts" ["ctrl-?"],
        Help: "Help" [],
        Playlists: "Playlists" [],
        Timeline: "Timeline" [],
        Timers: "Timers" [],
    }
    "Drawers" => {
        ShowsDrawer: "Shows drawer" ["ctrl-1"],
        MediaDrawer: "Media drawer" ["ctrl-2"],
        AudioDrawer: "Audio drawer" ["ctrl-3"],
        OverlayDrawer: "Overlays drawer" ["ctrl-4"],
        TemplatesDrawer: "Templates drawer" ["ctrl-5"],
        ScriptureDrawer: "Scripture drawer" ["ctrl-6"],
        CalendarDrawer: "Calendar drawer" ["ctrl-7"],
        FunctionsDrawer: "Functions drawer" ["ctrl-8"],
        TimersDrawer: "Timers drawer" [],
        PlayerDrawer: "Player drawer" ["ctrl-9"],
        LiveDrawer: "Live drawer" ["ctrl-0"],
        EffectsDrawer: "Effects drawer" ["ctrl-shift-e"],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Preset {
    FreeShow,
    Legacy,
}
impl Preset {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::FreeShow => "FreeShow",
            Self::Legacy => "GPUI legacy",
        }
    }
    fn keys(self, a: Action) -> Vec<Chord> {
        let defaults = match (self, a) {
            (
                Self::Legacy,
                Action::TogglePanels
                | Action::FocusMode
                | Action::ImportClipboard
                | Action::SplitSlide
                | Action::MuteMain,
            ) => &[],
            (Self::Legacy, Action::Clear) => &["f1"][..],
            (Self::Legacy, Action::Next) => &["right", "space", "pagedown"],
            (Self::Legacy, Action::Text) => &["b"],
            (Self::Legacy, Action::Find) => &["ctrl-f"],
            (Self::Legacy, Action::Redo) => &["ctrl-y"],
            (
                Self::Legacy,
                Action::Background | Action::Overlays | Action::Audio | Action::Export,
            ) => &[],
            (Self::Legacy, _) if matches!(a.section(), "Workspace" | "Drawers") => &[],
            (Self::Legacy, Action::Audience) => &["ctrl-o", "f5"],
            _ => a.defaults(),
        };
        defaults
            .iter()
            .map(|s| {
                Chord::from_key(&Keystroke::parse(s).expect("catalog keystroke"))
                    .expect("valid catalog shortcut")
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chord {
    key: String,
    primary: bool,
    alt: bool,
    shift: bool,
}
impl Chord {
    pub(super) fn from_key(k: &Keystroke) -> Result<Self> {
        let m = k.modifiers;
        ensure!(
            !m.platform || (cfg!(target_os = "macos") && !m.control),
            "System shortcut reserved"
        );
        let lower = k.key.to_lowercase();
        let key = match lower.as_str() {
            "period" => ".",
            "slash" | "/" if m.shift => "?",
            "slash" => "/",
            " " => "space",
            "return" => "enter",
            _ => &lower,
        };
        let chord = Self {
            key: key.into(),
            primary: m.control || m.platform,
            alt: m.alt,
            // GPUI reports Ctrl+? with Shift consumed on Linux and Windows.
            shift: m.shift && key != "?",
        };
        chord.validate()?;
        Ok(chord)
    }
    fn validate(&self) -> Result<()> {
        let key = self.key.as_str();
        let valid = matches!(
            key,
            "up" | "down"
                | "left"
                | "right"
                | "home"
                | "end"
                | "space"
                | "enter"
                | "pageup"
                | "pagedown"
                | "delete"
                | "backspace"
                | "insert"
        ) || (key.chars().count() == 1
            && !key
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c.is_uppercase()))
            || key
                .strip_prefix('f')
                .and_then(|v| v.parse::<u8>().ok())
                .is_some_and(|n| (1..=24).contains(&n) && key == format!("f{n}"));
        ensure!(
            valid,
            "Select a letter, number, symbol, navigation key or F1–F24"
        );
        ensure!(
            !(self.primary && self.alt && (key != "i" || self.shift))
                && !(self.alt && matches!(key, "f4" | "space"))
                && !(self.primary && matches!(key, "q" | "w" | "f4")),
            "System shortcut reserved"
        );
        Ok(())
    }
    pub(super) fn label(&self) -> String {
        let mut out = String::new();
        if self.primary {
            out.push_str(if cfg!(target_os = "macos") {
                "Cmd+"
            } else {
                "Ctrl+"
            })
        }
        if self.alt {
            out.push_str("Alt+")
        }
        if self.shift {
            out.push_str("Shift+")
        }
        out.push_str(match self.key.as_str() {
            "pageup" => "Page Up",
            "pagedown" => "Page Down",
            "backspace" => "Backspace",
            "space" => "Space",
            "enter" => "Enter",
            "up" => "Up",
            "down" => "Down",
            "left" => "Left",
            "right" => "Right",
            "home" => "Home",
            "end" => "End",
            "delete" => "Delete",
            "insert" => "Insert",
            other => return out + &other.to_uppercase(),
        });
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Map {
    pub(super) preset: Preset,
    bindings: BTreeMap<Action, Vec<Chord>>,
}
impl Map {
    pub(super) fn defaults(preset: Preset) -> Self {
        Self {
            preset,
            bindings: Action::ALL.iter().map(|&a| (a, preset.keys(a))).collect(),
        }
    }
    pub(super) fn validate(&self) -> Result<()> {
        let mut used = BTreeSet::new();
        for keys in self.bindings.values() {
            ensure!(
                keys.len() <= MAX_KEYS,
                "Too many keys assigned to a command"
            );
            for key in keys {
                key.validate()?;
                ensure!(used.insert(key), "Duplicate shortcut {}", key.label());
            }
        }
        Ok(())
    }
    pub(super) fn load(path: &Path, existing: bool) -> Result<Self> {
        if !path.try_exists()? {
            // Remember the installation's first preset before session.json is created.
            let map = Self::defaults(if existing {
                Preset::Legacy
            } else {
                Preset::FreeShow
            });
            map.write(path)?;
            return Ok(map);
        }
        use std::io::Read;
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(65537)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= 65536, "Shortcut file exceeds 64 KiB");
        let mut map: Self = serde_json::from_slice(&data)?;
        // Upgrade existing keymaps without reclaiming reassigned keys.
        for action in [
            Action::TogglePanels,
            Action::FocusMode,
            Action::MuteMain,
            Action::ImportClipboard,
            Action::SplitSlide,
            Action::CopySlide,
            Action::CutSlide,
            Action::PasteSlide,
            Action::SelectSlides,
            Action::RemoveSelection,
        ] {
            if !map.bindings.contains_key(&action) {
                let mut keys = map.preset.keys(action);
                keys.retain(|k| !map.bindings.values().any(|assigned| assigned.contains(k)));
                map.bindings.insert(action, keys);
            }
        }
        map.validate()?;
        Ok(map)
    }
    pub(super) fn write(&self, path: &Path) -> Result<()> {
        self.validate()?;
        crate::save(path, &serde_json::to_vec_pretty(self)?)
    }
    pub(super) fn keys(&self, a: Action) -> &[Chord] {
        self.bindings.get(&a).map(Vec::as_slice).unwrap_or_default()
    }
    pub(super) fn labels(&self, a: Action) -> String {
        self.keys(a)
            .iter()
            .map(Chord::label)
            .collect::<Vec<_>>()
            .join(" / ")
    }
    fn owner(&self, key: &Chord) -> Option<Action> {
        self.bindings
            .iter()
            .find_map(|(&a, keys)| keys.contains(key).then_some(a))
    }
    // Pure preview, including every owner that would lose a binding. Callers
    // persist and install this map only after explicit conflict confirmation.
    pub(super) fn edit(
        &self,
        a: Action,
        slot: Option<usize>,
        key: Option<Chord>,
    ) -> Result<(Self, Vec<Action>)> {
        let mut keys = self.keys(a).to_vec();
        match (slot, key) {
            (None, None) => keys = self.preset.keys(a),
            (None, Some(k)) => keys.push(k),
            (Some(i), new) => {
                ensure!(i < keys.len(), "Binding no longer exists");
                if let Some(k) = new {
                    keys[i] = k
                } else {
                    keys.remove(i);
                }
            }
        }
        let mut proposed = self.clone();
        let mut conflicts = Vec::new();
        for (&owner, list) in &mut proposed.bindings {
            if owner != a && keys.iter().any(|key| list.contains(key)) {
                conflicts.push(owner);
                list.retain(|k| !keys.contains(k));
            }
        }
        proposed.bindings.insert(a, keys);
        proposed.validate()?;
        Ok((proposed, conflicts))
    }
    pub(super) fn lookup(&self, k: &Keystroke, focused: bool, held: bool) -> Option<Action> {
        let chord = Chord::from_key(k).ok()?;
        let a = self.owner(&chord)?;
        // Only the conventional Save chord may cross a native editor boundary.
        if !focused && !(a == Action::Save && chord.primary && !chord.shift && chord.key == "s") {
            return None;
        }
        if held
            && !matches!(
                a,
                Action::Next
                    | Action::Previous
                    | Action::Above
                    | Action::Below
                    | Action::ZoomIn
                    | Action::ZoomOut
            )
        {
            return None;
        }
        Some(a)
    }
}
