//! A virtual list of shows outside the current service. Keep the source
//! immutable from the first search until the insert completes. Never put
//! private shows, notes or paths on the system clipboard.
use super::{Book, insert_project_shows, store::Entry};
use crate::{Cmd, Context, Desk, Field, Project, Window, field, sections, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{Subscription, Task, Timer, UniformListScrollHandle};
use gpui_component::input::InputEvent;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
mod archive;
#[cfg(test)]
mod tests;
mod view;
pub(crate) use view::Dragging;

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Tags(super::tags::Action),
    Library,
    Current,
    Copy,
    Recall,
    Clear,
    SelectAll,
    Pick(u64, usize, bool, bool),
    Cycle,
    Reverse,
    Filter,
    Archived,
    SetArchive(u64, bool, bool),
    ArchiveAccess(u64),
    CancelArchive,
    Add(Option<usize>),
    Drop(u64, usize, sections::Token),
}

#[derive(Clone)]
enum Source {
    Library(Arc<Book>),
    Project(Arc<Project>, Arc<Vec<(usize, Entry)>>),
}
impl Source {
    fn from_project(p: Project, selected: Option<Vec<usize>>) -> Self {
        let indices = selected.unwrap_or_else(|| (0..p.shows.len()).collect());
        let entries = indices
            .into_iter()
            .filter_map(|i| {
                let s = p.shows.get(i)?;
                let mut entry = Entry::from_show(s, String::new());
                if let Some(data) = p.interchange_data.as_deref() {
                    super::tags::extend_search(
                        s,
                        &data["manifest"]["tags"]["show"],
                        &mut entry.search,
                    );
                    let category = &data["manifest"]["categories"][&entry.category];
                    entry.archived = category["isArchive"] == true;
                    entry.locked |= data["entries"][&s.key]["entry"]["locked"] == true;
                }
                Some((i, entry))
            })
            .collect();
        Self::Project(Arc::new(p), Arc::new(entries))
    }
    fn name(&self) -> &str {
        match self {
            Self::Project(p, _) => &p.name,
            Self::Library(b) => &b.name,
        }
    }
    fn entry(&self, i: usize) -> Option<&Entry> {
        match self {
            Self::Project(_, xs) => xs.get(i).map(|(_, e)| e),
            Self::Library(b) => b.entries.get(i),
        }
    }
    fn category(&self, e: &Entry) -> String {
        match self {
            Self::Project(p, _) => p
                .interchange_data
                .as_deref()
                .and_then(|data| data["manifest"]["categories"][&e.category]["name"].as_str())
                .unwrap_or(&e.category)
                .to_owned(),
            Self::Library(b) => b.category(&e.category),
        }
    }
    fn insert(&self, p: &Project, selected: &[usize], before: Option<usize>) -> Result<Project> {
        match self {
            Self::Library(b) => b.insert_shows(p, selected, before),
            Self::Project(source, entries) => {
                let rows = selected
                    .iter()
                    .map(|&i| entries.get(i).map(|r| r.0).context("Show missing"))
                    .collect::<Result<Vec<_>>>()?;
                insert_project_shows(p, source, &rows, before)
            }
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Sort {
    #[default]
    Original,
    Title,
    Number,
    Modified,
    Created,
    Used,
    Author,
    Slides,
}
impl Sort {
    fn time_index(self) -> Option<usize> {
        match self {
            Self::Modified => Some(0),
            Self::Created => Some(1),
            Self::Used => Some(2),
            _ => None,
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Original => Self::Title,
            Self::Title => Self::Number,
            Self::Number => Self::Modified,
            Self::Modified => Self::Created,
            Self::Created => Self::Used,
            Self::Used => Self::Author,
            Self::Author => Self::Slides,
            Self::Slides => Self::Original,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Original => "Order",
            Self::Title => "Title",
            Self::Number => "Number",
            Self::Modified => "Modified",
            Self::Created => "Created",
            Self::Used => "Last used",
            Self::Author => "Author",
            Self::Slides => "Slides",
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Starred,
    Locked,
    Unlabeled,
}
impl Filter {
    fn next(self) -> Self {
        match self {
            Self::All => Self::Starred,
            Self::Starred => Self::Locked,
            Self::Locked => Self::Unlabeled,
            Self::Unlabeled => Self::All,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::All => "All shows",
            Self::Starred => "Favorites",
            Self::Locked => "Locked",
            Self::Unlabeled => "Unlabeled",
        }
    }
}
#[derive(Default, Clone)]
struct Options {
    archived: bool,
    sort: Sort,
    reverse: bool,
    filter: Filter,
}
impl Options {
    fn search(&self, s: &Source, text: &str) -> Vec<usize> {
        let q = text.to_lowercase();
        let terms = q.split_whitespace().take(32).collect::<Vec<_>>();
        let mut ids = Vec::new();
        for i in 0.. {
            let Some(e) = s.entry(i) else { break };
            if e.archived != self.archived
                || e.private
                || matches!(s,Source::Library(b) if b.categories.get(&e.category).is_some_and(|c|c["isArchive"]==true))
            {
                continue;
            }
            let visible = match self.filter {
                Filter::All => true,
                Filter::Starred => e.favorite,
                Filter::Locked => e.locked,
                Filter::Unlabeled => e.category.is_empty(),
            };
            if !visible {
                continue;
            }
            if !terms.iter().all(|word| e.search.contains(word)) {
                let category = s.category(e).to_lowercase();
                if !terms
                    .iter()
                    .all(|w| e.search.contains(w) || category.contains(w))
                {
                    continue;
                }
            }
            ids.push(i);
        }
        match self.sort {
            Sort::Original => {}
            Sort::Slides => ids.sort_by_key(|&id| s.entry(id).unwrap().count),
            Sort::Number => ids.sort_by_cached_key(|&id| {
                let n = &s.entry(id).unwrap().number;
                (
                    n.is_empty(),
                    n.parse::<u64>().unwrap_or(u64::MAX),
                    n.to_lowercase(),
                )
            }),
            Sort::Created | Sort::Modified | Sort::Used => {
                let n = self.sort.time_index().unwrap();
                ids.sort_by_key(|&id| std::cmp::Reverse(s.entry(id).unwrap().timestamps[n]));
            }
            Sort::Title | Sort::Author => ids.sort_by_cached_key(|&id| {
                let e = s.entry(id).unwrap();
                if self.sort == Sort::Title {
                    e.title.to_lowercase()
                } else {
                    e.author.to_lowercase()
                }
            }),
        }
        if self.reverse {
            ids.reverse()
        }
        ids
    }
}
#[derive(Default)]
struct Results {
    ids: Vec<usize>,
    marked: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
}
impl Results {
    fn pick(&mut self, pos: usize, ctrl: bool, shift: bool) -> Result<()> {
        ensure!(pos < self.ids.len(), "Show list changed");
        self.cursor = Some(pos);
        if !ctrl {
            self.marked.clear();
        }
        if shift {
            let a = *self.anchor.get_or_insert(0);
            self.marked.extend(a.min(pos)..=a.max(pos));
        } else {
            if !self.marked.insert(pos) {
                self.marked.remove(&pos);
            }
            self.anchor = Some(pos)
        }
        Ok(())
    }
    fn selected(&self, at: Option<usize>) -> Result<Vec<usize>> {
        if let Some(pos) = at
            && !self.marked.contains(&pos)
        {
            return Ok(vec![*self.ids.get(pos).context("Show list changed")?]);
        }
        ensure!(!self.marked.is_empty(), "Select one or more shows");
        Ok(self.marked.iter().map(|&pos| self.ids[pos]).collect())
    }
}
#[derive(Default)]
pub(crate) struct Drawer {
    source: Option<Source>,
    clipboard: Option<Source>,
    revision: u64,
    choice: u64,
    confirm: bool,
    options: Options,
    input: Option<Field>,
    events: Option<Subscription>,
    keys: Option<Subscription>,
    results: Results,
    scroll: UniformListScrollHandle,
    search: Option<Task<()>>,
    busy: bool,
    pub(super) waiting: bool,
}
impl Drawer {
    pub(crate) fn reset(&mut self) {
        self.invalidate();
        self.source = None;
        self.waiting = false;
        self.events = None;
        self.keys = None;
        self.input = None;
    }
    fn selection_changed(&mut self) {
        self.confirm = false;
        self.choice = self.choice.wrapping_add(1);
    }
    fn invalidate(&mut self) {
        self.selection_changed();
        self.revision = self.revision.wrapping_add(1);
        self.results = Results::default();
        self.search = None;
        self.scroll = UniformListScrollHandle::new();
    }
    pub(crate) fn query(&self) -> Option<&Field> {
        self.source.as_ref().and(self.input.as_ref())
    }
    pub(crate) fn copied(&self) -> bool {
        self.clipboard.is_some()
    }
    pub(crate) fn active(&self) -> bool {
        self.source.is_some() || self.waiting || self.search.is_some()
    }
}
impl Desk {
    fn pool_key(&mut self, k: &gpui::Keystroke, cx: &mut Context<Self>) {
        if self.page != "Show" || self.drawer != "Shows" || self.popup.is_some() {
            return;
        }
        cx.stop_propagation();
        let rows = &mut self.pool.results;
        let Some(end) = rows.ids.len().checked_sub(1) else {
            return;
        };
        let next = match (k.key.as_str(), rows.cursor) {
            ("up", None) => end,
            ("up", Some(i)) => i.saturating_sub(1),
            (_, None) => 0,
            (_, Some(i)) => (i + 1).min(end),
        };
        if rows.pick(next, false, k.modifiers.shift).is_ok() {
            self.pool.selection_changed();
            self.pool
                .scroll
                .scroll_to_item(next, gpui::ScrollStrategy::Center);
            cx.notify();
        }
    }
    fn pool_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.pool;
        p.invalidate();
        let rev = p.revision;
        let Some(s) = p.source.clone() else { return };
        let options = p.options.clone();
        let text = value(p.input.as_ref().unwrap(), cx);
        p.search = Some(cx.spawn_in(w, async move |this, cx| {
            if !text.is_empty() {
                Timer::after(Duration::from_millis(90)).await;
            }
            let ids = cx
                .background_executor()
                .spawn(async move { options.search(&s, &text) })
                .await;
            let _ = this.update_in(cx, |d, _, cx| {
                if d.pool.revision == rev {
                    d.pool.results.ids = ids;
                    d.pool.search = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn pool_source(&mut self, s: Source, w: &mut Window, cx: &mut Context<Self>) {
        let desk = cx.entity().downgrade();
        let p = &mut self.pool;
        p.waiting = false;
        p.options = Options::default();
        p.source = Some(s);
        let input = field("", "Search shows…", 1, w, cx);
        // Text input consumes the move actions before key-down capture. Only
        // intercept navigation for this field while its focus is active.
        use gpui::Focusable;
        let focus = input.read(cx).focus_handle(cx);
        p.keys = Some(cx.intercept_keystrokes(move |e, w, cx| {
            let k = &e.keystroke;
            let m = k.modifiers;
            if !m.control
                && !m.platform
                && !m.alt
                && matches!(k.key.as_str(), "up" | "down")
                && focus.is_focused(w)
            {
                let _ = desk.update(cx, |d, cx| d.pool_key(k, cx));
            }
        }));
        p.events = Some(
            cx.subscribe_in(&input, w, |d, _, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::Change) {
                    d.pool_query(w, cx)
                } else if matches!(event, InputEvent::PressEnter { .. })
                    && !d.pool.results.ids.is_empty()
                    && d.drawer == "Shows"
                {
                    // Keep focus on the input for a first Return. The next
                    // Return adds the selection instead of taking a slide.
                    if d.pool.results.marked.is_empty() {
                        if d.pool.results.pick(0, false, false).is_ok() {
                            d.pool.selection_changed();
                            d.pool
                                .scroll
                                .scroll_to_item(0, gpui::ScrollStrategy::Center);
                            cx.notify();
                        }
                    } else if !d.pool.busy {
                        d.handle(Cmd::Pool(Action::Add(None)), w, cx)
                    }
                }
            }),
        );
        p.input = Some(input);
        self.pool_query(w, cx);
    }
    pub(crate) fn pool_loaded(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pool.waiting || matches!(self.pool.source, Some(Source::Library(_))) {
            self.pool.waiting = false;
            if let Some(b) = self.catalog.book.clone() {
                self.pool_source(Source::Library(b), w, cx)
            } else {
                self.pool.source = None;
                self.pool.invalidate();
                self.status = "Create a library or import your FreeShow folder in Library".into();
            }
        }
    }
    pub(crate) fn browse_saved(
        &mut self,
        load: impl FnOnce() -> Result<Project> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_project_home();
        self.drawer = "Shows";
        self.pool.invalidate();
        self.pool.source = None;
        self.pool.waiting = false;
        let rev = self.pool.revision;
        self.pool.search = Some(cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load().map(|p| Source::from_project(p, None)) })
                .await;
            let _ = this.update_in(cx, |d, w, cx| {
                if d.pool.revision != rev {
                    return;
                }
                d.pool.search = None;
                match result {
                    Ok(s) => d.pool_source(s, w, cx),
                    Err(e) => d.status = format!("Cannot open saved shows • {e}"),
                }
                cx.notify();
            });
        }));
    }
    pub(crate) fn pool_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(self.page == "Show", "Return to Show first");
        match action {
            Tags(a) => self.tag_action(a, w, cx)?,
            Current => {
                self.pool.reset();
                self.find(w, cx);
            }
            Library => {
                if let Some(b) = self.catalog.book.clone() {
                    self.pool_source(Source::Library(b), w, cx);
                } else if !self.catalog.initialized || self.catalog.busy {
                    self.pool.waiting = true;
                    self.catalog_open(w, cx)
                } else {
                    self.execute(Cmd::Page("Library"), w, cx)?;
                }
            }
            Copy => {
                let indices = (0..self.project().shows.len())
                    .filter(|&i| self.order.marked(i))
                    .collect::<Vec<_>>();
                ensure!(!indices.is_empty(), "Select project rows first");
                ensure!(
                    indices
                        .iter()
                        .all(|&i| self.project().shows[i].data["private"] != true),
                    "Select public shows only"
                );
                let n = indices.len();
                self.pool.clipboard =
                    Some(Source::from_project(self.project().clone(), Some(indices)));
                self.order.clear_marks();
                self.status = format!("Copied {n} to Shows → Copied");
            }
            Recall => {
                let s = self.pool.clipboard.clone().context("Copy shows first")?;
                self.pool_source(s, w, cx);
            }
            Clear => {
                self.pool.clipboard = None;
                self.pool_action(Current, w, cx)?;
            }
            Pick(rev, pos, ctrl, shift) => {
                ensure!(self.pool.revision == rev, "Search changed");
                self.pool.results.pick(pos, ctrl, shift)?;
                self.pool.selection_changed();
            }
            SelectAll => {
                self.pool.selection_changed();
                let results = &mut self.pool.results;
                if results.marked.len() == results.ids.len() {
                    results.marked.clear();
                } else {
                    results.marked = (0..results.ids.len()).collect()
                }
                results.anchor = None;
                results.cursor = None;
            }
            Cycle | Reverse | Filter => {
                let options = &mut self.pool.options;
                match action {
                    Cycle => {
                        options.sort = options.sort.next();
                        options.reverse = false
                    }
                    Reverse => options.reverse = !options.reverse,
                    _ => options.filter = options.filter.next(),
                }
                self.pool_query(w, cx)
            }
            Archived => {
                ensure!(
                    matches!(self.pool.source, Some(Source::Library(_))),
                    "Choose a library"
                );
                self.pool.options.archived = !self.pool.options.archived;
                self.pool_query(w, cx);
            }
            SetArchive(choice, on, confirmed) => self.pool_archive(choice, on, confirmed, w, cx)?,
            CancelArchive => self.pool.confirm = false,
            ArchiveAccess(choice) => {
                ensure!(self.pool.choice == choice, "Selection changed");
                self.pool.confirm = false;
                self.toggle_archive_access(crate::api::archive::Source::Show, cx)?;
            }
            Add(at) => self.pool_insert(at, None, w, cx)?,
            Drop(rev, pos, target) => {
                ensure!(self.pool.revision == rev, "Search changed while dragging");
                let i = self.order.resolve(self.project(), &target)?;
                self.pool_insert(Some(pos), Some(i), w, cx)?;
            }
        }
        Ok(())
    }
    fn pool_insert(
        &mut self,
        at: Option<usize>,
        before: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.project_switch_guard(cx)?;
        sections::writable(self.project())?;
        ensure!(!self.pool.busy, "Adding shows…");
        ensure!(
            !self.pool.options.archived,
            "Restore the selected copies before adding them"
        );
        if matches!(self.pool.source, Some(Source::Library(_))) {
            ensure!(!self.catalog.busy, "Library is busy");
        }
        self.pool.selection_changed();
        let rows = self.pool.results.selected(at)?;
        let source = self.pool.source.clone().context("Choose a source")?;
        let rev = self.pool.revision;
        let session = self.writer.revision();
        let p = self.project().clone();
        let start = before.unwrap_or(p.shows.len());
        let n = rows.len();
        self.pool.busy = true;
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { source.insert(&p, &rows, before) })
                .await;
            let _ = this.update_in(cx, |d, w, cx| {
                d.pool.busy = false;
                if d.writer.revision() != session
                    || d.pool.revision != rev
                    || d.page != "Show"
                    || d.drawer != "Shows"
                    || d.project_switch_guard(cx).is_err()
                {
                    d.status = "Add cancelled • the project or source changed".into();
                } else {
                    match result {
                        Err(e) => d.status = format!("Cannot add shows • {e:#}"),
                        Ok(project) => {
                            d.checkpoint();
                            d.selection = crate::Selection {
                                project,
                                show: start,
                                cue: 0,
                            };
                            d.changed(w, cx);
                            d.pool.results.marked.clear();
                            d.pool.results.anchor = None;
                            d.pool.results.cursor = None;
                            d.status = format!("Added {n} to the project");
                        }
                    }
                }
                d.sync(cx);
            });
        })
        .detach();
        Ok(())
    }
}
