//! Project browser in the operator's left column. The tree is rebuilt only
//! when its filter, expansion state or underlying shelf changes.
use super::*;
use gpui::{App, Subscription, UniformListScrollHandle};
use gpui_component::input::InputEvent;
use std::collections::{HashMap, HashSet};
mod archive;
#[cfg(test)]
mod tests;
mod view;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Projects,
    Recent,
    Templates,
    Archive,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Name,
    Date,
    Count,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Nav {
    Show,
    Back,
    Tab(Tab),
    Sort,
    Folder(String),
    Form,
    Manage(String),
    Cancel,
    MoveTo(String, String),
    Archive(bool),
    ArchiveAccess,
    Template(bool),
    BrowseShows,
    Duplicate,
    Update,
    History,
    Review(String),
    Restore(String),
}
#[derive(Default)]
pub(super) struct Rail {
    pub(super) visible: bool,
    pub(super) generation: u64,
    pub(super) form: bool,
    pub(super) confirm: Option<(Nav, u64)>,
    history: bool,
    query: Option<Field>,
    events: Option<Subscription>,
    filter: String,
    tab: Tab,
    sort: Sort,
    expanded: HashSet<String>,
    rows: Vec<(String, usize)>,
    scroll: UniformListScrollHandle,
}
impl Rail {
    pub(super) fn hide(&mut self) {
        self.visible = false;
        self.generation = self.generation.wrapping_add(1);
        self.confirm = None;
        self.form = false;
        self.history = false;
    }
    fn search(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        if self.query.is_some() {
            return;
        }
        let input = field("", "Search projects…", 1, w, cx);
        self.events = Some(
            cx.subscribe_in(&input, w, |d, input, event: &InputEvent, w, cx| {
                if !d.project_home_visible() {
                    return;
                }
                let o = &mut d.organization;
                match event {
                    InputEvent::Change => {
                        o.rail.filter = value(&input, cx)
                            .trim()
                            .chars()
                            .take(180)
                            .collect::<String>()
                            .to_lowercase();
                        o.rail.rebuild(&o.shelf);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } if !o.busy => {
                        if let Some((key, _)) = o.rail.rows.first() {
                            let a = if o.shelf.items[key].count.is_none() {
                                Action::Home(Nav::Folder(key.clone()))
                            } else {
                                Action::Open(key.clone())
                            };
                            d.handle(Cmd::Organize(a), w, cx);
                        }
                    }
                    _ => {}
                }
            }),
        );
        self.query = Some(input);
    }
    fn list(&self, shelf: &Shelf) -> Vec<(String, usize)> {
        let mut result = vec![];
        let mut children: HashMap<&str, Vec<(&String, &shelf::Item)>> = HashMap::new();
        let tree = self.tab == Tab::Projects && self.filter.is_empty();
        let items = if self.tab == Tab::Recent {
            shelf.recent()
        } else {
            shelf.items.iter().collect()
        };
        for (key, item) in items {
            if !match self.tab {
                Tab::Projects => !item.archived,
                Tab::Recent => !item.archived && item.count.is_some(),
                Tab::Templates => !item.archived && item.template,
                Tab::Archive => item.archived,
            } {
                continue;
            }
            if !self.filter.is_empty()
                && !item.name.to_lowercase().contains(&self.filter)
                && !item.date.contains(&self.filter)
            {
                continue;
            }
            if self.tab == Tab::Recent {
                result.push((key.clone(), 0));
                continue;
            }
            children
                .entry(if tree { item.parent.as_str() } else { "" })
                .or_default()
                .push((key, item));
        }
        let mut stack = vec![("", 0)];
        while let Some((parent, depth)) = stack.pop() {
            if !parent.is_empty() {
                result.push((parent.to_owned(), depth - 1));
                if !tree || !self.expanded.contains(parent) {
                    continue;
                }
            }
            if let Some(mut items) = children.remove(parent) {
                let order = self.sort;
                items.sort_by_cached_key(|(_, i)| {
                    (
                        i.count.is_some(),
                        std::cmp::Reverse(if order == Sort::Date {
                            i.date.as_str()
                        } else {
                            ""
                        }),
                        std::cmp::Reverse(if order == Sort::Count { i.count } else { None }),
                        i.name.to_lowercase(),
                    )
                });
                stack.extend(
                    items
                        .into_iter()
                        .rev()
                        .map(|(id, _)| (id.as_str(), depth + 1)),
                );
            }
        }
        result
    }
    pub(super) fn rebuild(&mut self, shelf: &Shelf) {
        if !self.visible {
            return;
        }
        self.expanded.retain(|key| shelf.items.contains_key(key));
        self.rows = self.list(shelf);
        self.scroll = UniformListScrollHandle::new();
    }
}
impl Desk {
    pub(crate) fn project_switch_guard(&self, cx: &App) -> Result<()> {
        ensure!(!self.locked, "Unlock the desk first");
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            value(&self.project_title, cx) == self.project().name
                && value(&self.date, cx) == self.project().date
                && value(&self.agenda, cx) == self.project().agenda,
            "Finish editing the project details first"
        );
        Ok(())
    }
    pub(crate) fn project_home_visible(&self) -> bool {
        self.page == "Show" && self.organization.rail.visible
    }
    pub(crate) fn leave_project_home(&mut self) {
        self.organization.rail.hide();
    }
    pub(super) fn project_navigation(
        &mut self,
        nav: Nav,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Nav::*;
        let o = &mut self.organization;
        if nav == Back {
            o.rail.hide();
            return Ok(());
        }
        ensure!(self.page == "Show", "Open Show first");
        if nav == Show {
            o.rail.hide();
            o.rail.visible = true;
            o.rail.search(w, cx);
            o.rail.rebuild(&o.shelf);
            o.selection = None;
            o.name = Some(field("", "Folder or project name", 1, w, cx));
            if !o.busy {
                self.org_request(Request::Read, w, cx);
            }
            return Ok(());
        }
        ensure!(
            o.rail.visible && !o.busy && o.loaded,
            "Reload the project list"
        );
        let r = &mut o.rail;
        let confirm = r.confirm.take();
        let name = || value(o.name.as_ref().unwrap(), cx);
        let selected = || o.selection.clone().context("Choose a project");
        match nav {
            Show | Back => unreachable!(),
            Tab(tab) => {
                r.tab = tab;
                r.form = false;
                o.selection = None;
                if tab == self::Tab::Projects {
                    o.folder.clear();
                }
            }
            Folder(key) => {
                ensure!(
                    o.shelf.items.get(&key).is_some_and(|i| i.count.is_none()),
                    "Unknown folder"
                );
                if !r.filter.is_empty() {
                    // Reveal the full path to a search hit instead of toggling
                    // an invisible branch while the filter still hides its children.
                    r.filter.clear();
                    r.query
                        .as_ref()
                        .unwrap()
                        .update(cx, |input, cx| input.set_value("", w, cx));
                    let mut at = key.as_str();
                    while let Some(item) = o.shelf.items.get(at) {
                        r.expanded.insert(at.to_owned());
                        at = &item.parent;
                    }
                    o.folder = key;
                } else if r.expanded.remove(&key) {
                    o.folder = o.shelf.items[&key].parent.clone();
                } else {
                    o.folder = key.clone();
                    r.expanded.insert(key);
                }
            }
            Sort => {
                r.sort = match r.sort {
                    self::Sort::Name => self::Sort::Date,
                    self::Sort::Date => self::Sort::Count,
                    self::Sort::Count => self::Sort::Name,
                }
            }
            Form | Cancel => {
                r.form = nav == Form;
                r.history = false;
                o.selection = None;
                o.name = Some(field("", "Folder or project name", 1, w, cx));
                return Ok(());
            }
            Manage(key) => {
                let item = o.shelf.items.get(&key).context("Missing item")?;
                r.form = true;
                r.history = false;
                o.name = Some(field(&item.name, "Name", 1, w, cx));
                o.selection = Some(key);
                return Ok(());
            }
            ArchiveAccess => {
                return self.toggle_archive_access(crate::api::archive::Source::Project, cx);
            }
            History => {
                r.history = !r.history;
                return Ok(());
            }
            BrowseShows => {
                let key = selected()?;
                let shelf = o.shelf.clone();
                ensure!(
                    shelf
                        .items
                        .get(&key)
                        .is_some_and(|i| !i.archived && i.count.is_some()),
                    "Choose a saved project"
                );
                self.browse_saved(move || shelf.open(&home().join("shelf"), &key), w, cx);
                return Ok(());
            }
            Review(id) => {
                let key = selected()?;
                self.project_switch_guard(cx)?;
                self.org_request(Request::Open(key, Some(id)), w, cx);
                return Ok(());
            }
            _ => {
                let needs_confirm = matches!(nav, Update | Restore(_));
                if needs_confirm {
                    let revision = self.writer.revision();
                    if confirm.as_ref() != Some(&(nav.clone(), revision)) {
                        r.confirm = Some((nav, revision));
                        return Ok(());
                    }
                }
                let change = match nav {
                    Archive(on) => {
                        ensure!(!self.locked, "Unlock the desk first");
                        let key = selected()?;
                        ensure!(
                            o.shelf
                                .items
                                .get(&key)
                                .is_some_and(|item| item.archived != on),
                            "Refresh this saved project"
                        );
                        Change::Archive(key, on)
                    }
                    Template(on) => Change::Template(selected()?, on),
                    Duplicate => Change::Duplicate {
                        key: selected()?,
                        parent: o.folder.clone(),
                        name: name(),
                    },
                    MoveTo(key, target) => {
                        ensure!(key != target, "Choose another destination");
                        Change::Move(key, target)
                    }
                    Update => {
                        let key = selected()?;
                        self.project_switch_guard(cx)?;
                        Change::Update(key, self.project().clone())
                    }
                    Restore(id) => Change::Restore(selected()?, id),
                    _ => unreachable!(),
                };
                self.org_request(Request::Change(change), w, cx);
                return Ok(());
            }
        }
        r.rebuild(&o.shelf);
        Ok(())
    }
}
