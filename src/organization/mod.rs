//! Active service organization and personal project folders. Categories and
//! smart searches are part of the project and use its regular undo/autosave.
mod categories;
mod panel;
mod rail;
pub(crate) use rail::Nav;
pub(crate) mod remote;
mod shelf;
#[cfg(test)]
mod tests;
use crate::{
    Cmd, Context, Desk, Field, Project, Show, Window, field, home,
    show::{id, string},
    value,
};
use anyhow::{Context as _, Result, ensure};
pub(crate) use categories::{Filter, Kind, Scope, favorite, manifest};
use serde_json::{Value as V, json};
use shelf::{Change, Shelf};
pub(crate) use shelf::{IndexWrite, lock_index};
use std::sync::Arc;

fn label(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.len() <= 180 && !name.chars().any(char::is_control),
        "Use a name of 1–180 bytes without control characters"
    );
    Ok(name.to_owned())
}
#[derive(Debug, Clone)]
pub(crate) enum Action {
    Home(Nav),
    Filter(Filter),
    Page(usize),
    Picking,
    Star(usize),
    Assign(usize),
    New(bool),
    Update,
    Kind(Kind),
    Archive,
    Remove,
    Projects(bool),
    Reload,
    Browse(String),
    Choose(String),
    Cancel,
    Create(bool),
    Move,
    Rename,
    Delete,
    Open(String),
}
#[derive(Default)]
pub(crate) struct State {
    pub(crate) filter: Filter,
    kind: Kind,
    title: Option<Field>,
    rule: Option<Field>,
    page: usize,
    projects: bool,
    picking: bool,
    shelf: Arc<Shelf>,
    busy: bool,
    loaded: bool,
    folder: String,
    selection: Option<String>,
    name: Option<Field>,
    rail: rail::Rail,
}
enum Request {
    Read,
    Change(Change),
    Open(String, Option<String>),
}
enum Response {
    Index(Shelf),
    Project(String, Project, bool),
}
impl Desk {
    pub(crate) fn open_organization(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.organization.rail.hide();
        self.organization.page = 0;
        self.organization.picking = false;
        self.org_fields(w, cx);
        self.organization.name = Some(field("", "Folder or project name", 1, w, cx));
        self.organization.selection = None;
        if !self.organization.busy {
            self.org_request(Request::Read, w, cx);
        }
    }
    fn org_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let o = &mut self.organization;
        let project = &self.selection.project;
        let name = match o.filter {
            Filter::Smart(_) | Filter::Category(_) => o.filter.label(project),
            _ => "",
        };
        let rule = o.filter.rule(project);
        o.kind = rule.as_ref().map_or(Kind::Title, |r| r.kind);
        o.title = Some(field(name, "Category name", 1, w, cx));
        o.rule = Some(field(
            rule.as_ref().map_or("", |r| r.value.as_str()),
            "Contains…",
            1,
            w,
            cx,
        ));
    }
    fn org_request(&mut self, req: Request, w: &mut Window, cx: &mut Context<Self>) {
        self.organization.busy = true;
        let revision = self.writer.revision();
        let from_rail = self.organization.rail.visible;
        let generation = self.organization.rail.generation;
        if matches!(req, Request::Open(..)) {
            self.import_target.invalidate();
        }
        let expected = self.import_target;
        let shelf = self.organization.shelf.clone();
        let root = home().join("shelf");
        let task = cx.background_executor().spawn(async move {
            match req {
                Request::Read => Shelf::read(&root).map(Response::Index),
                Request::Change(change) => {
                    (*shelf).clone().update(&root, change).map(Response::Index)
                }
                Request::Open(key, version) => {
                    let result = if let Some(id) = version.as_deref() {
                        shelf.open_version(&root, &key, id)
                    } else {
                        shelf.open(&root, &key)
                    };
                    result.map(|p| Response::Project(key, p, version.is_some()))
                }
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |d, w, cx| {
                let o = &mut d.organization;
                o.busy = false;
                match result {
                    Err(e) => d.status = format!("Projects • {e}"),
                    Ok(Response::Index(s)) => {
                        if !s.items.contains_key(&o.folder) {
                            o.folder.clear();
                        }
                        o.shelf = Arc::new(s);
                        o.rail.rebuild(&o.shelf);
                        o.rail.form = false;
                        o.rail.confirm = None;
                        o.selection = None;
                        o.loaded = true;
                        o.name = Some(field("", "Folder or project name", 1, w, cx));
                        o.page = 0;
                    }
                    Ok(Response::Project(key, project, history)) => {
                        let still_here = if from_rail {
                            d.page == "Show" && o.rail.visible && o.rail.generation == generation
                        } else {
                            d.page == "Organize" && o.projects
                        };
                        if d.import_target != expected
                            || !still_here
                            || d.locked
                            || d.writer.revision() != revision
                            || d.project_switch_guard(cx).is_err()
                        {
                            d.status = "Open cancelled".into();
                        } else if let Err(e) = d.archive_session() {
                            d.status = format!("Cannot back up current project • {e}");
                        } else {
                            d.checkpoint();
                            d.selection = crate::Selection {
                                project,
                                show: 0,
                                cue: 0,
                            };
                            d.page = "Show";
                            d.drawer = "";
                            d.organization.filter = Filter::All;
                            d.changed(w, cx);
                            d.status = if history {
                                "Opened an earlier version • saved project unchanged"
                            } else {
                                "Opened an editable copy • previous service backed up"
                            }
                            .into();
                            if !history {
                                d.org_request(Request::Change(Change::Opened(key)), w, cx);
                            }
                        }
                    }
                }
                d.sync(cx);
            });
        })
        .detach();
    }
    pub(crate) fn organize(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Action::Home(nav) = a {
            return self.project_navigation(nav, w, cx);
        }
        if matches!(a, Action::Open(_) | Action::Create(true)) {
            self.project_switch_guard(cx)?;
        }
        let o = &mut self.organization;
        let f = o.filter.clone();
        let input = |s: &Option<Field>| -> Result<String> {
            Ok(value(s.as_ref().context("Open Organize first")?, cx))
        };
        match a {
            Action::Filter(filter) => {
                o.picking = false;
                o.filter = filter;
                o.page = 0;
                self.org_fields(w, cx);
                self.find(w, cx);
            }
            Action::Kind(kind) => o.kind = kind,
            Action::Page(page) => o.page = page,
            Action::Picking => {
                o.picking = !o.picking;
                o.page = 0;
            }
            Action::Projects(v) => {
                o.projects = v;
                o.page = 0;
            }
            Action::Star(_)
            | Action::Assign(_)
            | Action::New(_)
            | Action::Update
            | Action::Archive
            | Action::Remove => {
                let mut p = self.selection.project.clone();
                let next = match a {
                    Action::Star(i) => {
                        categories::assign(&mut p, i, None, true)?;
                        f
                    }
                    Action::Assign(i) => {
                        let key = match &f {
                            Filter::Category(k) => Some(k.as_str()),
                            Filter::Unlabeled => None,
                            _ => anyhow::bail!("Choose a regular category first"),
                        };
                        categories::assign(&mut p, i, key, false)?;
                        f
                    }
                    Action::New(_) | Action::Update => {
                        let (key, smart) = match (&a, &f) {
                            (Action::New(s), _) => (None, *s),
                            (Action::Update, Filter::Category(k)) => (Some(k.as_str()), false),
                            (Action::Update, Filter::Smart(k)) => (Some(k.as_str()), true),
                            _ => anyhow::bail!("Choose a category"),
                        };
                        let rule = input(&o.rule)?;
                        categories::save_category(
                            &mut p,
                            key,
                            &input(&o.title)?,
                            smart.then_some((o.kind, &rule[..])),
                        )?
                    }
                    Action::Remove => {
                        categories::forget(&mut p, &f)?;
                        Filter::All
                    }
                    Action::Archive => {
                        let Filter::Category(ref k) = f else {
                            anyhow::bail!("Choose a regular category")
                        };
                        categories::archive_category(&mut p, k)?;
                        f
                    }
                    _ => unreachable!(),
                };
                if o.filter != next {
                    o.picking = false;
                    o.page = 0;
                }
                o.filter = next;
                // Don't restart timers or replace the live cue for a category edit.
                self.checkpoint();
                self.selection.project = p;
                self.writer.enqueue(self.project());
                if !matches!(a, Action::Star(_) | Action::Assign(_)) {
                    self.org_fields(w, cx);
                }
                self.find(w, cx);
            }
            _ => {
                ensure!(!o.busy, "Project list is busy");
                let chosen = || o.selection.clone().context("Choose a project or folder");
                let req = match a {
                    Action::Reload => Request::Read,
                    Action::Browse(key) => {
                        ensure!(
                            key.is_empty()
                                || o.shelf.items.get(&key).is_some_and(|i| i.count.is_none()),
                            "Choose a folder"
                        );
                        o.folder = key;
                        o.page = 0;
                        return Ok(());
                    }
                    Action::Choose(key) => {
                        let item = o.shelf.items.get(&key).context("Missing item")?;
                        o.name = Some(field(&item.name, "Name", 1, w, cx));
                        o.selection = Some(key);
                        return Ok(());
                    }
                    Action::Cancel => {
                        o.selection = None;
                        o.name = Some(field("", "Folder or project name", 1, w, cx));
                        return Ok(());
                    }
                    Action::Open(key) => Request::Open(key, None),
                    Action::Create(is_project) => {
                        ensure!(o.loaded, "Reload the folder list");
                        let mut name = input(&o.name)?;
                        if is_project && name.trim().is_empty() {
                            name = self.selection.project.name.clone();
                        }
                        Request::Change(Change::Add {
                            parent: o.folder.clone(),
                            name,
                            project: is_project.then(|| self.selection.project.clone()),
                        })
                    }
                    Action::Rename => Request::Change(Change::Rename(chosen()?, input(&o.name)?)),
                    Action::Move => Request::Change(Change::Move(chosen()?, o.folder.clone())),
                    Action::Delete => Request::Change(Change::Empty(chosen()?)),
                    _ => unreachable!(),
                };
                self.org_request(req, w, cx);
            }
        }
        Ok(())
    }
}
