//! The operator's physical keyboard goes through the same command dispatcher
//! as the toolbar, including output locks and edit-before-navigation checks.
use super::*;
use model::{Action as A, Chord, Map, Preset};
mod model;
mod navigation;
mod panel;
mod slides;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
enum Change {
    Listen(A, Option<usize>),
    Remove(A, usize),
    Revert(A),
    Reset(Preset),
    Cancel,
    Confirm,
}
enum Pending {
    Slide(usize, std::sync::Weak<Show>),
    Listening(A, Option<usize>),
    Confirm(String, Map),
}
pub(super) struct Preferences {
    map: Map,
    slides: slides::Index,
    pub(crate) nav: navigation::Navigation,
    pending: Option<Pending>,
    notice: String,
    path: PathBuf,
    query: Field,
    _listener: Subscription,
}
impl Preferences {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let path = home().join("shortcuts.json");
        let existing = home().join("session.json").exists();
        let (map, notice) = match Map::load(&path, existing) {
            Ok(map) => (map, String::new()),
            Err(e) => (
                Map::defaults(if existing {
                    Preset::Legacy
                } else {
                    Preset::FreeShow
                }),
                format!("Using defaults. Could not load shortcuts — {e}"),
            ),
        };
        let query = field("", "Find a command or key", 1, w, cx);
        let listener = cx.subscribe(&query, |_, _, _: &gpui_component::input::InputEvent, cx| {
            cx.notify()
        });
        Self {
            map,
            slides: slides::Index::default(),
            nav: Default::default(),
            pending: None,
            notice,
            path,
            query,
            _listener: listener,
        }
    }
    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }
    fn install(&mut self, map: Map) -> Result<()> {
        // On disk errors leave the operator's active bindings unchanged.
        map.write(&self.path)?;
        self.map = map;
        self.pending = None;
        self.notice = "Keyboard shortcuts saved".into();
        Ok(())
    }
    fn edit(&mut self, a: A, slot: Option<usize>, key: Option<Chord>) -> Result<()> {
        let (map, conflicts) = self.map.edit(a, slot, key)?;
        if conflicts.is_empty() {
            return self.install(map);
        }
        let names = conflicts
            .iter()
            .map(|a| a.label())
            .collect::<Vec<_>>()
            .join(", ");
        let keys = map
            .keys(a)
            .iter()
            .filter(|k| !self.map.keys(a).contains(k))
            .map(Chord::label)
            .collect::<Vec<_>>()
            .join(", ");
        self.pending = Some(Pending::Confirm(
            format!(
                "Assign {keys} to “{}”? This removes conflicting keys from {names}.",
                a.label()
            ),
            map,
        ));
        Ok(())
    }
    fn change(&mut self, change: Change) -> Result<()> {
        self.notice.clear();
        match change {
            Change::Listen(a, slot) => self.pending = Some(Pending::Listening(a, slot)),
            Change::Remove(a, i) => return self.edit(a, Some(i), None),
            Change::Revert(a) => return self.edit(a, None, None),
            Change::Reset(p) => {
                self.pending = Some(Pending::Confirm(
                    format!("Replace all shortcuts with {} defaults?", p.label()),
                    Map::defaults(p),
                ))
            }
            Change::Confirm => {
                if let Some(Pending::Confirm(_, map)) = self.pending.take() {
                    self.install(map)?
                }
            }
            Change::Cancel => self.cancel(),
        }
        Ok(())
    }
    fn capture(&mut self, key: &Keystroke) {
        let Some(Pending::Listening(a, index)) = self.pending else {
            return;
        };
        self.notice.clear();
        if let Err(err) = Chord::from_key(key).and_then(|k| self.edit(a, index, Some(k))) {
            self.notice = err.to_string();
        }
    }
}
impl Desk {
    pub(crate) fn shortcut_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation_key(e, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.popup.is_some() {
            return;
        }
        let k = &e.keystroke;
        if self.canvas_key(e, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        let canvas = self.page == "Edit" && self.editor.canvas_focus.is_focused(w);
        let focused = self.focus.is_focused(w);
        if k.key == "escape"
            && !k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.platform
            && !k.modifiers.shift
        {
            w.prevent_default();
            cx.stop_propagation();
            if e.is_held {
                return;
            }
            if self.shortcuts.pending.is_some() || !focused {
                if self.shortcuts.pending.is_some() {
                    self.shortcuts.cancel();
                    self.shortcuts.notice.clear();
                }
                w.focus(&self.focus);
                cx.notify();
                return;
            }
            let command = if self.page == "Edit" && self.editor.position.discard_pending {
                Position("keep")
            } else if !self.menu.is_empty() {
                Dismiss
            } else if self.marks.active() {
                Bulk(multiselect::Action::Done)
            } else if !self.drawer.is_empty() {
                Drawer(self.drawer)
            } else if self.panels_hidden.is_some() {
                TogglePanels
            } else if self.page != "Show" {
                Page("Show")
            } else {
                Clear("All")
            };
            self.handle(command, w, cx);
            return;
        }
        // Keep all live commands silent in the shortcut editor, even after
        // capture succeeds and the OS sends repeats of the newly bound key.
        if self.page == "Shortcuts" {
            if focused && self.shortcuts.pending.is_some() {
                w.prevent_default();
                cx.stop_propagation();
                if !e.is_held {
                    self.capture_shortcut(k, w, cx);
                    cx.notify();
                }
            }
            return;
        }
        // The canvas owns item editing. Avoid dispatching whole-slide shortcuts
        // like Cut and Duplicate on a selection of one or more items.
        if canvas
            && matches!(
                self.shortcuts.map.lookup(k, true, e.is_held),
                Some(A::Undo | A::Redo)
            )
        {
            let redo = self.shortcuts.map.lookup(k, true, false) == Some(A::Redo);
            w.prevent_default();
            cx.stop_propagation();
            match self.canvas_history(redo, cx) {
                Ok(true) => self.status.clear(),
                Ok(false) => self.handle(Undo(redo), w, cx),
                Err(err) => self.status = err.to_string(),
            }
            cx.notify();
            return;
        }
        let Some(action) = self.shortcuts.map.lookup(k, focused, e.is_held) else {
            if focused
                && !e.is_held
                && !self.locked
                && self.page == "Show"
                && self.menu.is_empty()
                && let Some(cue) = self
                    .shortcuts
                    .slides
                    .target(&self.selection.project.shows[self.selection.show], k)
                    .or_else(|| self.group_letter(k, w))
                    .or_else(|| self.auto_letter(k, w))
            {
                w.prevent_default();
                cx.stop_propagation();
                self.handle(Take(cue), w, cx);
            }
            return;
        };
        let Some(command) = self.shortcut_command(action) else {
            return;
        };
        w.prevent_default();
        cx.stop_propagation();
        self.handle(command, w, cx);
    }

    fn shortcut_command(&self, action: A) -> Option<Cmd> {
        Some(match action {
            A::Next => Move(1),
            A::Previous => Move(-1),
            A::Above | A::Below => {
                let dir = if action == A::Above { -1 } else { 1 };
                if self.page == "Show" {
                    Take(self.rows.vertical(self.selection.cue, dir)?)
                } else {
                    Move(dir)
                }
            }
            A::First => Move(-99),
            A::Last => Move(99),
            A::Take => Take(self.selection.cue),
            A::Clear => Clear("All"),
            A::Background => Clear("Media"),
            A::Text => Clear("Text"),
            A::Overlays => Clear("Overlays"),
            A::Audio => Clear("Audio"),
            A::Timer => Clear("Timer"),
            A::StartTimer => StartTimer,
            A::Loop => Loop,
            A::Lock => Lock,
            A::Audience => ToggleOutput(false),
            A::Stage => ToggleOutput(true),
            A::Fullscreen => Fullscreen,
            A::TogglePanels => TogglePanels,
            A::FocusMode => FocusMode,
            A::MuteMain => MuteMain,
            A::ImportClipboard => ImportClipboard,
            A::SplitSlide if self.page == "Show" => SplitSlide,
            A::SplitSlide => return None,
            A::Find => Search,
            A::Replace => Page("Replace"),
            A::New => New,
            A::Import => Open("Shows"),
            A::Save if self.page == "Draw" => Sketch(crate::drawing::Action::Save),
            A::Save if self.page == "Edit" => Apply,
            A::Save => Save(true),
            A::Export => ExportProject,
            A::NewProject => NewProject,
            A::Open => Open("Project"),
            A::Packed => ExportPacked,
            A::Undo => Undo(false),
            A::Redo => Undo(true),
            A::Add => Add,
            A::SelectSlides
                if self.page == "Show" && (self.drawer.is_empty() || self.marks.active()) =>
            {
                Bulk(multiselect::Action::All)
            }
            A::RemoveSelection if self.page == "Show" && self.marks.active() => {
                Bulk(multiselect::Action::Ask)
            }
            A::SelectSlides | A::RemoveSelection => return None,
            A::CopySlide => CopySlide,
            A::CutSlide => CutSlide,
            A::PasteSlide => PasteSlide,
            A::Duplicate => Duplicate,
            A::Disable => ToggleDisabled,
            A::End => ToggleEnd,
            A::Earlier => Shift(-1),
            A::Later => Shift(1),
            A::Show => Page("Show"),
            A::Edit => Page("Edit"),
            A::StagePage => Page("Stage"),
            A::Draw => Page("Draw"),
            A::Settings => Page("Settings"),
            A::ToggleEdit => Page(if self.page == "Edit" { "Show" } else { "Edit" }),
            A::CycleView => {
                let modes = views::Mode::ALL;
                let index = modes.iter().position(|m| *m == self.prefs.mode)?;
                ViewMode(modes[(index + 1) % modes.len()])
            }
            A::ZoomIn => Zoom(-1),
            A::ZoomOut => Zoom(1),
            A::Shortcuts => Page("Shortcuts"),
            A::Help => Page("Help"),
            A::Playlists => Page("Playlists"),
            A::Timeline => Page("Timeline"),
            A::Timers => Page("Timers"),
            A::ShowsDrawer => Drawer("Shows"),
            A::MediaDrawer => Drawer("Media"),
            A::AudioDrawer => Drawer("Audio"),
            A::OverlayDrawer => Drawer("Overlays"),
            A::TemplatesDrawer => Drawer("Templates"),
            A::ScriptureDrawer => Drawer("Scripture"),
            A::CalendarDrawer => Drawer("Calendar"),
            A::FunctionsDrawer => Drawer("Functions"),
            A::TimersDrawer => Drawer("Timers"),
            A::PlayerDrawer => Drawer("Player"),
            A::LiveDrawer => Drawer("Live"),
            A::EffectsDrawer => Drawer("Effects"),
        })
    }
}
