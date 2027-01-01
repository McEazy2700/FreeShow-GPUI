//! A stage draft is local to the operator until Save & use commits the layout.
//! Switching layouts never changes the audience frame or advances the show.
mod assignment;
mod layout;
mod link;
pub(crate) use assignment::Target;
pub use link::layouts::PeerControl;
pub(crate) use link::layouts::PeerLayoutRequest;
#[path = "../migration/stage.rs"]
mod migration;
mod options;
mod render;
mod sources;
#[cfg(test)]
mod tests;
mod view;

use crate::{Desk, Field, field, home, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, PathPromptOptions, Window};
use layout::*;
pub(crate) use render::Cache;
pub use render::Snapshot;
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug)]
pub enum Action {
    ShareStage(link::mirror::Choice),
    Peer(PeerControl),
    SetupLink,
    HostLink,
    ReviewLink,
    JoinLink,
    CopyLink,
    SendLink,
    StopLink,
    SendChat,
    ClearChat,
    Builtin,
    Use(usize),
    New(bool),
    Edit,
    Duplicate,
    Save,
    Cancel,
    Import,
    Export,
    Delete,
    Confirm,
    Undo,
    Redo,
    Grid,
    Pick(usize),
    Add(Kind),
    Remove,
    Move(i32),
    Copy,
    Color(u32),
    Configure(options::Change),
    Header(options::Header),
    ChordOption(crate::chords::Setting),
    ChooseTimer(Option<String>),
    Background(u32),
    Bold,
    Size(i16),
    Align,
    Hide,
    Expand,
    Center,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    origin: [f32; 2],
    initial: Rect,
    resize: bool,
    moved: bool,
}

type Version = (Arc<Layout>, usize);
struct Draft {
    editing: Option<usize>,
    data: Arc<Layout>,
    name: Field,
    selected: usize,
    text: Field,
    undo: Vec<Version>,
    redo: Vec<Version>,
    drag: Option<Drag>,
    grid: bool,
}
impl Draft {
    fn new(
        data: Arc<Layout>,
        editing: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Self {
        Self {
            name: field(&data.name, "Stage name", 1, w, cx),
            text: field(&data.items[0].label, "Text", 2, w, cx),
            data,
            editing,
            selected: 0,
            undo: vec![],
            redo: vec![],
            drag: None,
            grid: false,
        }
    }
    fn snapshot(&self, cx: &App) -> Arc<Layout> {
        let mut data = self.data.clone();
        let name = value(&self.name, cx);
        if name.trim() != data.name {
            Arc::make_mut(&mut data).name = name.trim().to_owned();
        }
        if let Some(item) = data.items.get(self.selected)
            && item.kind == Kind::Label
        {
            let text = value(&self.text, cx);
            if item.label != text {
                Arc::make_mut(&mut data).items[self.selected].label = text;
            }
        }
        data
    }
    fn checkpoint(&mut self) {
        if self.undo.len() >= 40 {
            self.undo.remove(0);
        }
        self.undo.push((self.data.clone(), self.selected));
        self.redo.clear();
    }
    fn choose(&mut self, i: usize, w: &mut Window, cx: &mut Context<Desk>) {
        self.drag = None;
        self.selected = i.min(self.data.items.len().saturating_sub(1));
        self.text = field(
            self.data.items.get(self.selected).map_or("", |i| &i.label),
            "Text",
            2,
            w,
            cx,
        );
    }
    fn update(&mut self, action: Action, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        use Action::*;
        self.data = self.snapshot(cx);
        self.drag = None;
        let n = self.selected;
        match action {
            Undo | Redo => {
                let (from, to) = if matches!(action, Undo) {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                if let Some((data, idx)) = from.pop() {
                    to.push((self.data.clone(), n));
                    self.data = data;
                    self.choose(idx, w, cx);
                }
            }
            Grid => self.grid ^= true,
            Pick(i) => self.choose(i, w, cx),
            Add(_) | Copy => {
                ensure!(
                    self.data.items.len() < MAX_ITEMS,
                    "At most {MAX_ITEMS} items"
                );
                self.checkpoint();
                let mut item = if let Add(kind) = action {
                    Item::new(kind)
                } else {
                    self.data.items.get(n).context("Select an item")?.clone()
                };
                for _ in 0..12 {
                    if !self.data.items.iter().any(|i| i.rect == item.rect) {
                        break;
                    }
                    let moved = item.rect.drag([40., 40.], false, false);
                    item.rect = if moved == item.rect {
                        item.rect.drag([-160., -160.], false, false)
                    } else {
                        moved
                    };
                }
                Arc::make_mut(&mut self.data).items.push(item);
                self.choose(self.data.items.len() - 1, w, cx);
            }
            Header(op) => {
                self.checkpoint();
                Arc::make_mut(&mut self.data).header(op);
            }
            Background(color) => {
                self.checkpoint();
                Arc::make_mut(&mut self.data).background = color;
            }
            _ => {
                ensure!(n < self.data.items.len(), "Select an item");
                self.checkpoint();
                let items = &mut Arc::make_mut(&mut self.data).items;
                let len = items.len();
                let item = &mut items[n];
                match action {
                    Remove => {
                        items.remove(n);
                        self.choose(n, w, cx);
                    }
                    Move(by) => {
                        let next = n.saturating_add_signed(by as isize).min(len - 1);
                        items.swap(n, next);
                        self.choose(next, w, cx);
                    }
                    Configure(op) => item.change(op),
                    Hide => item.visible ^= true,
                    ChordOption(option) => item.chords.change(option),
                    ChooseTimer(id) => item.timer = id,
                    Bold => item.bold ^= true,
                    Size(by) => item.size = item.size.saturating_add_signed(by).clamp(12, 400),
                    Color(c) => item.fg = c,
                    Align => {
                        item.align = match item.align.as_str() {
                            "left" => "center",
                            "center" => "right",
                            _ => "left",
                        }
                        .to_owned()
                    }
                    Center => {
                        let [_, _, w, h] = item.rect.0;
                        item.rect = Rect([(1920 - w) / 2, (1080 - h) / 2, w, h]);
                    }
                    Expand => item.rect = Rect([0, 0, 1920, 1080]),
                    _ => anyhow::bail!("Unavailable stage action"),
                }
            }
        }
        Ok(())
    }
    fn press(&mut self, point: [f32; 2], handle: f32, w: &mut Window, cx: &mut Context<Desk>) {
        self.data = self.snapshot(cx);
        self.drag = None;
        let [px, py] = point;
        let hit = self
            .data
            .items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, i)| i.visible)
            .find_map(|(n, item)| {
                let [x, y, w, h] = item.rect.0.map(|v| v as f32);
                if !(x..=x + w).contains(&px) || !(y..=y + h).contains(&py) {
                    return None;
                }
                let resize =
                    (px >= x + w - handle.min(w * 0.42)) && (py >= y + h - handle.min(h * 0.42));
                Some((n, item.rect, resize))
            });
        if let Some((i, initial, resize)) = hit {
            if i != self.selected {
                self.choose(i, w, cx);
            }
            self.drag = Some(Drag {
                origin: point,
                initial,
                resize,
                moved: false,
            });
        }
    }
    fn drag(&mut self, point: [f32; 2]) {
        if let Some(mut drag) = self.drag {
            let delta = [point[0] - drag.origin[0], point[1] - drag.origin[1]];
            let rect = drag.initial.drag(delta, drag.resize, self.grid);
            if rect == self.data.items[self.selected].rect {
                return;
            }
            if !drag.moved {
                self.checkpoint();
                drag.moved = true;
                self.drag = Some(drag);
            }
            Arc::make_mut(&mut self.data).items[self.selected].rect = rect;
        }
    }
}

pub struct Designer {
    chat_draft: Field,
    posted: link::Board,
    link: link::Panel,
    book: Book,
    draft: Option<Draft>,
    confirm: bool,
    error: Option<String>,
    output_cache: Cache,
    edit_cache: Cache,
}
fn path() -> PathBuf {
    home().join("stages.json")
}
impl Designer {
    pub(crate) fn dynamic_name(&self) -> &str {
        self.book
            .active
            .and_then(|i| self.book.layouts.get(i))
            .map_or("", |layout| layout.name.as_str())
    }
    pub fn uses_timer(&self, id: Option<&str>) -> bool {
        self.book
            .active
            .and_then(|n| self.book.layouts.get(n))
            .is_some_and(|layout| {
                layout.items.iter().any(|i| {
                    i.kind == Kind::Timer
                        && i.visible
                        && (id.is_none() || i.timer.is_none() || i.timer.as_deref() == id)
                })
            })
    }
    pub fn has_output(&self) -> bool {
        self.book
            .active
            .and_then(|n| self.book.layouts.get(n))
            .is_some_and(|l| l.has_output())
    }
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (book, error) = match Book::read(&path()) {
            Ok(book) => (book, None),
            Err(e) => (
                Book::default(),
                Some(format!("Cannot load stages.json • {e}")),
            ),
        };
        Self {
            book,
            chat_draft: field("", "Message for this stage layout", 1, w, cx),
            posted: Default::default(),
            link: Default::default(),
            draft: None,
            confirm: false,
            error,
            output_cache: Cache::default(),
            edit_cache: Cache::default(),
        }
    }
    fn commit(&mut self, mut book: Book) -> Result<()> {
        if let Some(error) = &self.error {
            anyhow::bail!(error.clone());
        }
        book.assign_keys();
        book.write(&path())?;
        self.clear_chat();
        self.book = book;
        Ok(())
    }
    pub(crate) fn clear_chat(&mut self) {
        self.posted = Default::default();
        self.link = Default::default();
    }
    fn accepts_chat(&self) -> bool {
        self.book
            .active
            .and_then(|n| self.book.layouts.get(n))
            .is_some_and(|l| l.items.iter().any(|i| i.visible && i.kind == Kind::Chat))
    }
    fn message_for(&self, layout: &Arc<Layout>) -> Arc<str> {
        if self.posted.text.is_empty()
            || self
                .book
                .active
                .and_then(|n| self.book.layouts.get(n))
                .is_some_and(|l| Arc::ptr_eq(layout, l))
        {
            self.posted.text.clone()
        } else {
            Arc::from("")
        }
    }
    fn active(&self) -> Arc<Layout> {
        self.book
            .active
            .and_then(|i| self.book.layouts.get(i))
            .cloned()
            .unwrap_or_default()
    }
}
impl Desk {
    pub fn stage_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        if matches!(action, Save | Builtin | Use(_) | Confirm) {
            ensure!(!self.locked, "Unlock output before changing stage layout");
        }
        let d = &mut self.designer;
        let confirmed = std::mem::take(&mut d.confirm);
        match action {
            Peer(op) => return self.peer_control(op),
            ShareStage(_) | SetupLink | HostLink | ReviewLink | JoinLink | CopyLink | SendLink
            | StopLink => {
                return self.link_action(action, w, cx);
            }
            SendChat | ClearChat => {
                ensure!(
                    self.page == "Stage" && d.draft.is_none(),
                    "Open the Stage page"
                );
                if matches!(action, SendChat) {
                    ensure!(
                        !self.locked && d.accepts_chat(),
                        "Unlock a layout with Stage chat first"
                    );
                    let draft = value(&d.chat_draft, cx);
                    let message = draft.trim();
                    ensure!(
                        !message.is_empty()
                            && message.chars().count() <= 240
                            && !message.chars().any(char::is_control),
                        "Enter 1–240 characters on one line"
                    );
                    d.posted.push(false, message.to_owned());
                } else {
                    d.posted = Default::default();
                    d.link.clear_draft(w, cx);
                }
                d.chat_draft
                    .update(cx, |state, cx| state.set_value("", w, cx));
            }
            Builtin | Use(_) => {
                let mut book = d.book.clone();
                book.active = if let Use(i) = action { Some(i) } else { None };
                d.commit(book)?;
            }
            New(split) => {
                let layout = if split {
                    Layout::split()
                } else {
                    Layout::default()
                };
                d.draft = Some(Draft::new(Arc::new(layout), None, w, cx));
            }
            Edit | Duplicate => {
                let mut layout = d.active();
                let index = if matches!(action, Duplicate) {
                    Arc::make_mut(&mut layout).name.push_str(" copy");
                    None
                } else {
                    d.book.active
                };
                d.draft = Some(Draft::new(layout, index, w, cx));
            }
            Save => {
                let draft = d.draft.as_ref().context("Choose a stage layout")?;
                let layout = draft.snapshot(cx);
                let mut book = d.book.clone();
                if let Some(n) = draft.editing {
                    *book.layouts.get_mut(n).context("Stage layout missing")? = layout;
                    book.active = Some(n);
                } else {
                    book.active = Some(book.layouts.len());
                    book.layouts.push(layout);
                }
                d.commit(book)?;
                d.draft = None;
                self.status = "Stage layout saved".into();
            }
            Cancel => d.draft = None,
            Delete => d.confirm = true,
            Confirm => {
                ensure!(confirmed, "Confirm deletion first");
                let mut book = d.book.clone();
                let i = book.active.context("Select a saved layout")?;
                if let Some(key) = book.keys.get(i)
                    && let Some(name) = self.displays.assigned_stage(key)
                {
                    anyhow::bail!(
                        "Change the layout assigned to {name} in Settings before deleting it"
                    );
                }
                book.remove(i)?;
                d.commit(book)?;
            }
            Import => self.import_stage(w, cx),
            Export => {
                let snapshot = d
                    .draft
                    .as_ref()
                    .map_or_else(|| d.active(), |e| e.snapshot(cx));
                self.export_stage(snapshot, cx)?;
            }
            _ => d
                .draft
                .as_mut()
                .context("Choose a stage layout")?
                .update(action, w, cx)?,
        }
        Ok(())
    }
    fn import_stage(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import .fsstage".into()),
        });
        let exec = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = match rx.await {
                Ok(Ok(Some(files))) => {
                    exec.spawn(async move {
                        let path = files.first().context("Select a layout")?;
                        ensure!(crate::show::local_file(path), "Choose a local file");
                        ensure!(
                            path.metadata()?.len() <= 2_000_000,
                            "Stage layout exceeds 2 MB"
                        );
                        Layout::decode(&std::fs::read(path)?)
                    })
                    .await
                }
                Ok(Err(e)) => Err(e),
                _ => return,
            };
            let _ = this.update_in(cx, |d, w, cx| {
                match result {
                    Ok(layout) if d.designer.draft.is_none() => {
                        d.designer.draft = Some(Draft::new(Arc::new(layout), None, w, cx));
                        d.status = "Review the imported stage before saving".into();
                    }
                    Ok(_) => d.status = "Finish the current layout before importing".into(),
                    Err(e) => d.status = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn export_stage(&self, layout: Arc<Layout>, cx: &mut Context<Self>) -> Result<()> {
        let bytes = layout.encode()?;
        let safe = layout
            .name
            .replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
        let rx = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(home),
            Some(&format!("{safe}.fsstage")),
        );
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = match rx.await {
                Ok(Ok(Some(mut path))) => {
                    if path.extension().is_none() {
                        path.set_extension("fsstage");
                    }
                    exec.spawn(async move { crate::show::save(&path, &bytes) })
                        .await
                        .map_or_else(|e| e.to_string(), |_| "Stage exported".into())
                }
                Ok(Err(e)) => e.to_string(),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = status;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
