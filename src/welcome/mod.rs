//! First-run choices are a local draft until Get started. Reopening setup
//! from Settings never switches the active profile or moves project files.
pub(crate) mod clock;
#[cfg(test)]
mod tests;
mod tour;
pub(crate) use tour::Track;
mod view;
use crate::{Cmd, Desk, catalog, home, locale};
use anyhow::{Context as _, Result};
use gpui::{Context, KeyDownEvent, ScrollStrategy, UniformListScrollHandle, Window};
use std::{collections::HashMap, sync::OnceLock};

gpui::actions!(setup, [NextControl, PreviousControl]);

pub(crate) fn bindings(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("tab", NextControl, Some("Welcome")),
        gpui::KeyBinding::new("shift-tab", PreviousControl, Some("Welcome")),
    ]);
}

type Strings = [String; 9];
fn labels(index: usize) -> &'static Strings {
    static LABELS: OnceLock<HashMap<String, Strings>> = OnceLock::new();
    let packs = LABELS.get_or_init(|| {
        serde_json::from_str(include_str!("messages.json")).expect("bundled setup messages")
    });
    locale::choices()
        .get(index)
        .and_then(|(code, _)| packs.get(code))
        .unwrap_or(&packs["en"])
}
fn selected() -> usize {
    locale::choices()
        .iter()
        .position(|(c, _)| locale::selected(c))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Start,
    Language,
    Clock,
    Location,
    Guide,
    Restore,
}
#[derive(Debug, Clone, Copy)]
enum Act {
    Press(Control),
    Choose(usize),
    Cancel,
    Profiles,
    Edit,
    Toggle,
}

struct Form {
    first: bool,
    language: usize,
    h24: bool,
    focus: Control,
    keyboard: bool,
    picker: Option<usize>,
    scroll: UniformListScrollHandle,
    location: bool,
    error: String,
}
impl Form {
    fn new(first: bool) -> Self {
        Self {
            first,
            language: selected(),
            h24: if first {
                clock::system()
            } else {
                clock::current()
            },
            focus: Control::Start,
            keyboard: false,
            picker: None,
            scroll: Default::default(),
            location: false,
            error: String::new(),
        }
    }
    fn focus_language(&mut self, index: usize) {
        self.picker = Some(index);
        self.scroll.scroll_to_item(index, ScrollStrategy::Center);
    }
    fn key(&mut self, k: &str, shift: bool) -> Option<Act> {
        use Control::*;
        self.keyboard = true;
        let n = locale::choices().len();
        if let Some(i) = self.picker {
            match k {
                "escape" => self.picker = None,
                "enter" | "return" | "space" => return Some(Act::Choose(i)),
                "tab" => self.picker = None,
                "home" => self.focus_language(0),
                "end" => self.focus_language(n - 1),
                "up" | "left" => self.focus_language((i + n - 1) % n),
                "down" | "right" => self.focus_language((i + 1) % n),
                _ if k.chars().count() == 1 => {
                    if let Some(next) = (1..=n).map(|d| (i + d) % n).find(|&j| {
                        locale::choices()[j]
                            .1
                            .to_lowercase()
                            .starts_with(&k.to_lowercase())
                    }) {
                        self.focus_language(next)
                    }
                }
                _ => (),
            }
            if k != "tab" {
                return None;
            }
        }
        match k {
            "escape" if self.location => self.location = false,
            "escape" if !self.first => return Some(Act::Cancel),
            "escape" => self.focus = Start,
            "tab" => {
                self.location = false;
                let order: &[Control] = if self.first {
                    &[Start, Language, Clock, Location, Guide, Restore]
                } else {
                    &[Start, Language, Clock, Location, Restore]
                };
                let i = order
                    .iter()
                    .position(|c| *c == self.focus)
                    .unwrap_or_default();
                self.focus = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
            }
            "g" if self.first => return Some(Act::Press(Guide)),
            "enter" | "return" | "space" if self.location => return Some(Act::Profiles),
            "enter" | "return" | "space" => return Some(Act::Press(self.focus)),
            "left" | "up" | "right" | "down" if self.focus == Language => {
                self.focus_language(self.language)
            }
            "left" | "right" if self.focus == Clock => return Some(Act::Press(Clock)),
            _ => (),
        }
        None
    }
    fn apply(&self, w: &mut Window, cx: &mut gpui::App) -> Result<()> {
        let (code, _) = locale::choices()
            .get(self.language)
            .context("Language unavailable")?;
        // Detect a linked or invalid clock destination before saving language.
        crate::profiles::read_preference(&home().join("clock.txt"))?;
        if self.first || !locale::selected(code) {
            locale::select(code, w, cx)?;
        }
        clock::set(self.h24)
    }
}

pub(crate) struct Welcome(Option<Form>, Option<tour::Tour>);
impl Welcome {
    pub(crate) fn init(first_run: bool) -> Self {
        clock::init();
        Self(first_run.then(|| Form::new(true)), None)
    }
    pub(crate) fn active(&self) -> bool {
        self.0.is_some() || self.1.is_some()
    }
}

impl Desk {
    fn welcome_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.welcome.0.as_mut() else {
            return;
        };
        cx.stop_propagation();
        w.prevent_default();
        let m = e.keystroke.modifiers;
        let k = e.keystroke.key.as_str();
        if m.platform
            || m.control
            || m.alt
            || e.is_held && matches!(k, "space" | "enter" | "return" | "escape")
        {
            return;
        }
        if let Some(action) = form.key(k, m.shift) {
            self.welcome_action(action, w, cx)
        }
        cx.notify();
    }

    fn welcome_action(&mut self, action: Act, w: &mut Window, cx: &mut Context<Self>) {
        use Control::*;
        w.focus(&self.focus);
        cx.notify();
        let Some(f) = self.welcome.0.as_mut() else {
            if !matches!(self.page, "Language" | "General") {
                return;
            }
            match action {
                Act::Edit => self.welcome.0 = Some(Form::new(false)),
                Act::Toggle => {
                    if let Err(e) = clock::set(!clock::current()) {
                        self.status = e.to_string()
                    } else {
                        self.status.clear();
                        self.refresh_values(true);
                        self.sync(cx)
                    }
                }
                _ => (),
            }
            return;
        };
        f.error.clear();
        match action {
            Act::Press(Language) => {
                f.location = false;
                f.focus = Language;
                if f.picker.take().is_none() {
                    f.focus_language(f.language)
                }
            }
            Act::Choose(i) if i < locale::choices().len() => {
                f.language = i;
                f.picker = None;
                f.focus = Language;
            }
            Act::Press(Clock) => {
                f.focus = Clock;
                f.picker = None;
                f.location = false;
                f.h24 = !f.h24;
            }
            Act::Press(Location) => {
                f.focus = Location;
                f.picker = None;
                f.location = !f.location;
            }
            Act::Cancel | Act::Press(Restore) if !f.first => self.welcome.0 = None,
            Act::Press(Guide) if !f.first => (),
            Act::Press(Start | Restore | Guide) | Act::Profiles => {
                if let Err(e) = f.apply(w, cx) {
                    f.error = e.to_string();
                    return;
                }
                self.welcome.0 = None;
                self.refresh_values(true);
                match action {
                    Act::Press(Guide) => {
                        self.sync(cx);
                        self.welcome.1 = Some(tour::Tour::default());
                    }
                    Act::Profiles => self.handle(Cmd::Page("Profiles"), w, cx),
                    Act::Press(Restore) => {
                        // The first-run profile has no library. Initialize its
                        // search controls without racing a background load
                        // against the operator's backup file selection.
                        self.catalog_init(w, cx);
                        self.handle(Cmd::Page("Library"), w, cx);
                        self.handle(
                            Cmd::Catalog(catalog::Action::Migration(
                                catalog::migration::Action::Backup,
                            )),
                            w,
                            cx,
                        );
                    }
                    _ => self.sync(cx),
                }
            }
            _ => (),
        }
    }
}
