//! Snapshot FreeShow's Shows and Config folders without loading the entire
//! library into a service. I/O, indexing and preview compilation run off the UI.
mod backup;
mod bundle;
pub(crate) mod drawer;
mod duplicates;
pub(crate) use bundle::insert_project_shows;
#[path = "../importers/mod.rs"]
pub(crate) mod importers;
#[path = "../migration/mod.rs"]
pub(crate) mod migration;
mod panel;
mod store;
pub(crate) mod tags;
#[cfg(test)]
mod tests;
use crate::{Cmd, Context, Desk, Field, Window, field, home, value};
use anyhow::{Context as _, Result, ensure};
use bundle::Selection;
use gpui::{PathPromptOptions, Subscription, Task, Timer};
use gpui_component::input::InputEvent;
use serde_json::json;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use store::Book;

const PAGE: usize = 24;
#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Duplicates(duplicates::Action),
    Migration(migration::Action),
    Import,
    Create,
    Collection(usize),
    Refresh,
    Services(bool),
    Filter(usize),
    History,
    Stars,
    Page(usize),
    Preview(usize),
    Back,
    Add(bool),
    OpenService,
    Rename,
    Favorite,
    Archive,
    Category(usize),
    SaveCopy,
    Export(bool),
    ZipReview,
    ZipCancel,
    ZipWrite,
}
#[derive(Default, Clone)]
struct Filter {
    folder: Option<usize>,
    service: bool,
    history: bool,
    favorites: bool,
    category: Option<String>,
    query: String,
}
impl Filter {
    fn results(&self, b: &Book) -> Vec<usize> {
        let words = self
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        let matches = |text: &str| words.iter().all(|word| text.contains(word));
        if self.service {
            b.plans
                .iter()
                .enumerate()
                .filter(|(_, plan)| {
                    (self.history || !plan.archived)
                        && self.folder.is_none_or(|i| {
                            b.migration
                                .as_ref()
                                .is_some_and(|report| report.folder_of(&plan.key) == i)
                        })
                        && matches(&plan.search)
                })
                .map(|(i, _)| i)
                .collect()
        } else {
            b.entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    (self.history || (!e.archived && !e.private))
                        && (!self.favorites || e.favorite)
                        && self.category.as_ref().is_none_or(|key| key == &e.category)
                        && matches(&e.search)
                })
                .map(|(i, _)| i)
                .collect()
        }
    }
}
#[derive(Default)]
pub(crate) struct Catalog {
    duplicates: Option<duplicates::Session>,
    tags: tags::State,
    migration: migration::Wizard,
    zip_review: Option<Arc<Book>>,
    initialized: bool,
    busy: bool,
    sources: Vec<(PathBuf, String)>,
    book: Option<Arc<Book>>,
    search: Option<Field>,
    listener: Option<Subscription>,
    task: Option<Task<()>>,
    revision: u64,
    filter: Filter,
    page: usize,
    ids: Vec<usize>,
    preview: Option<(usize, Arc<Selection>)>,
    name: Option<Field>,
    category: usize,
    new_category: Option<Field>,
    title: Option<Field>,
}
enum ResultPage {
    Review(migration::Prepared),
    Install(migration::Kind, serde_json::Value),
    Collection(Vec<(PathBuf, String)>, Option<Book>),
    Updated(Book),
    Preview(usize, Selection),
    Exported(PathBuf),
}
fn root() -> PathBuf {
    home().join("catalog")
}
fn load(dir: Option<&Path>) -> Result<ResultPage> {
    let sources = Book::list(&root())?;
    let book = if let Some(dir) = dir {
        Some(Book::read(dir)?)
    } else {
        // One damaged snapshot should not prevent opening the rest.
        sources.iter().find_map(|(dir, _)| Book::read(dir).ok())
    };
    Ok(ResultPage::Collection(sources, book))
}
fn export(selection: &Selection, path: &Path, project: bool) -> Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("Choose an export folder")?)?;
    let bytes = if project {
        selection.project.interchange()?
    } else {
        selection.show().export()?
    };
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)
        .context("Choose a new file name to avoid replacing an existing show")?;
    Ok(())
}
impl Desk {
    pub(crate) fn catalog_open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.catalog.initialized {
            return;
        }
        self.catalog_init(w, cx);
        self.catalog_worker(|| load(None), w, cx);
    }
    pub(crate) fn catalog_init(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.catalog.initialized = true;
        self.catalog.title = Some(field("", "New library name", 1, w, cx));
        let input = field("", "Find title, author, number or opening words", 1, w, cx);
        self.catalog.listener =
            Some(
                cx.subscribe_in(&input, w, |d, _, event: &InputEvent, w, cx| {
                    if matches!(event, InputEvent::Change) {
                        d.catalog_query(w, cx);
                    }
                }),
            );
        self.catalog.search = Some(input);
    }
    fn catalog_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let c = &mut self.catalog;
        c.ids.clear();
        c.page = 0;
        c.revision = c.revision.wrapping_add(1);
        c.task = None;
        let rev = c.revision;
        let Some(book) = c.book.clone() else {
            return;
        };
        c.filter.query = c.search.as_ref().map_or(String::new(), |f| value(f, cx));
        let filter = c.filter.clone();
        c.task = Some(cx.spawn_in(w, async move |this, cx| {
            Timer::after(Duration::from_millis(80)).await;
            let results = cx
                .background_executor()
                .spawn(async move { filter.results(&book) })
                .await;
            let _ = this.update_in(cx, |desk, _, cx| {
                if desk.catalog.revision == rev {
                    desk.catalog.ids = results;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn catalog_worker(
        &mut self,
        work: impl FnOnce() -> Result<ResultPage> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.catalog.busy = true;
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |d, w, cx| {
                let c = &mut d.catalog;
                c.busy = false;
                match result {
                    Err(e) => {
                        d.pool.waiting = false;
                        d.status = format!("Library • {e:#}");
                    }
                    Ok(ResultPage::Review(pending)) => d.migration_review(pending, w, cx),
                    Ok(ResultPage::Install(kind, doc)) => {
                        if let Err(e) = d.install_migrated(kind, doc, w, cx) {
                            d.status = format!("Library • {e:#}");
                        }
                    }
                    Ok(ResultPage::Collection(sources, book)) => {
                        c.migration = Default::default();
                        d.status = format!(
                            "Library loaded • {} shows, {} projects",
                            book.as_ref().map_or(0, |b| b.entries.len()),
                            book.as_ref().map_or(0, |b| b.plans.len())
                        );
                        c.duplicates = None;
                        c.book = book.map(Arc::new);
                        c.sources = sources;
                        c.filter = Filter::default();
                        c.preview = None;
                        if let Some(q) = &c.search {
                            q.update(cx, |f, cx| f.set_value("", w, cx));
                        }
                        d.catalog_query(w, cx);
                        d.pool_loaded(w, cx);
                    }
                    Ok(ResultPage::Updated(book)) => {
                        c.duplicates = None;
                        c.book = Some(Arc::new(book));
                        c.preview = None;
                        d.status = "Saved a library copy".into();
                        d.catalog_query(w, cx);
                        d.pool_loaded(w, cx);
                    }
                    Ok(ResultPage::Preview(i, preview)) => {
                        if let Some(book) = &c.book
                            && !preview.service
                        {
                            c.name = Some(field(preview.show().name(), "Show title", 1, w, cx));
                            c.new_category = Some(field("", "New category (optional)", 1, w, cx));
                            c.category = book
                                .categories
                                .keys()
                                .position(|k| k == &book.entries[i].category)
                                .map_or(0, |n| n + 1);
                        }
                        c.preview = Some((i, Arc::new(preview)));
                    }
                    Ok(ResultPage::Exported(path)) => {
                        d.status = format!("Exported {}", path.display())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(test)]
    fn catalog_migrate(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        self.catalog_worker(
            move || {
                let b = Book::scan(&root(), &path)?;
                Ok(ResultPage::Collection(Book::list(&root())?, Some(b)))
            },
            w,
            cx,
        );
    }
    pub(crate) fn catalog_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if matches!(a, Action::Duplicates(duplicates::Action::Close)) {
            return self.duplicate_action(duplicates::Action::Close, w, cx);
        }
        ensure!(!self.catalog.busy, "Library is busy");
        if !matches!(a, Action::Duplicates(_)) {
            self.catalog.duplicates = None;
        }
        if matches!(a, Action::Archive) {
            ensure!(!self.locked, "Unlock the desk first");
        }
        let c = &mut self.catalog;
        if !matches!(a, Action::ZipWrite | Action::ZipReview) {
            c.zip_review = None;
        }
        let book = || c.book.clone().context("Import a library folder first");
        let selected = || c.preview.clone().context("Select a library item first");
        match a {
            Action::Duplicates(a) => self.duplicate_action(a, w, cx)?,
            Action::Migration(a) => self.migration_action(a, w, cx)?,
            Action::Refresh => {
                let selected = c.book.as_ref().map(|b| b.dir.clone());
                self.catalog_worker(move || load(selected.as_deref()), w, cx);
            }
            Action::Create => {
                let name = value(c.title.as_ref().context("Enter a name")?, cx);
                self.catalog_worker(
                    move || {
                        let b = Book::create(&root(), &name)?;
                        Ok(ResultPage::Collection(Book::list(&root())?, Some(b)))
                    },
                    w,
                    cx,
                );
            }
            Action::Collection(i) => {
                let dir = c.sources.get(i).context("Missing library")?.0.clone();
                self.catalog_worker(move || load(Some(&dir)), w, cx);
            }
            Action::Import => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Copy FreeShow library".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let answer = prompt.await;
                    let _ = this.update_in(cx, |desk, w, cx| {
                        match answer {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    if !desk.catalog.busy {
                                        desk.review_library(path, w, cx);
                                    }
                                }
                            }
                            Ok(Err(e)) => desk.status = e.to_string(),
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Back => c.preview = None,
            Action::Page(n) => c.page = n,
            Action::Services(_) | Action::Filter(_) | Action::History | Action::Stars => {
                match a {
                    Action::Services(services) => {
                        c.preview = None;
                        c.filter.service = services;
                    }
                    Action::History => c.filter.history = !c.filter.history,
                    Action::Stars => c.filter.favorites = !c.filter.favorites,
                    Action::Filter(i) => {
                        c.filter.category = match i {
                            0 => None,
                            1 => Some(String::new()),
                            _ => book()?.categories.keys().nth(i - 2).cloned(),
                        }
                    }
                    _ => unreachable!(),
                }
                self.catalog_query(w, cx);
            }
            Action::Category(i) => c.category = i,
            Action::Preview(i) => {
                let b = book()?;
                let service = c.filter.service;
                self.catalog_worker(
                    move || Ok(ResultPage::Preview(i, b.prepare(service, i)?)),
                    w,
                    cx,
                );
            }
            Action::Rename | Action::Favorite | Action::Archive => {
                let (i, selection) = selected()?;
                let b = book()?;
                ensure!(!selection.service, "Select a show");
                let title = value(c.name.as_ref().context("Choose a title")?, cx);
                let category = c.category;
                let new_category = c
                    .new_category
                    .as_ref()
                    .map_or_else(String::new, |f| value(f, cx));
                self.catalog_worker(
                    move || {
                        let mut b = (*b).clone();
                        let entry = &mut b.entries[i];
                        match a {
                            Action::Favorite => entry.favorite = !entry.favorite,
                            Action::Archive => entry.archived = !entry.archived,
                            Action::Rename => {
                                ensure!(
                                    !title.trim().is_empty() && title.len() <= 1024,
                                    "Enter a title up to 1 KiB"
                                );
                                let mut show = b.load(i)?;
                                show.data["name"] = json!(title.trim());
                                show.data["category"] = if !new_category.trim().is_empty() {
                                    json!(b.new_category(&new_category)?)
                                } else if category == 0 {
                                    serde_json::Value::Null
                                } else {
                                    json!(
                                        b.categories
                                            .keys()
                                            .nth(category - 1)
                                            .context("Missing category")?
                                    )
                                };
                                show.data["timestamps"]["modified"] =
                                    json!(chrono::Utc::now().timestamp_millis());
                                b.store(Some(i), show)?;
                                return Ok(ResultPage::Updated(b));
                            }
                            _ => unreachable!(),
                        }
                        b.persist()?;
                        Ok(ResultPage::Updated(b))
                    },
                    w,
                    cx,
                );
            }
            Action::SaveCopy => {
                let b = book()?;
                let project = self.project().clone();
                let show = self.selection.show;
                self.catalog_worker(
                    move || {
                        let mut b = (*b).clone();
                        b.copy_show(&project, show)?;
                        Ok(ResultPage::Updated(b))
                    },
                    w,
                    cx,
                );
            }
            Action::Add(_) | Action::OpenService => {
                let (_, preview) = selected()?;
                let (p, index) = if matches!(a, Action::OpenService) {
                    ensure!(preview.service, "Select a saved service");
                    self.archive_session()?;
                    (preview.project.clone(), 0)
                } else {
                    (preview.append(self.project())?, self.project().shows.len())
                };
                self.checkpoint();
                self.selection = crate::Selection {
                    project: p,
                    show: index,
                    cue: 0,
                };
                self.page = if matches!(a, Action::Add(true)) {
                    "Edit"
                } else {
                    "Show"
                };
                self.drawer = "";
                self.changed(w, cx);
                self.status = if preview.service {
                    "Opened a copy of the saved service"
                } else {
                    "Added a separate copy to this project"
                }
                .into();
            }
            Action::ZipReview => {
                c.zip_review = Some(book()?);
            }
            Action::ZipCancel => {}
            Action::ZipWrite => {
                let reviewed = c.zip_review.take().context("Review the library first")?;
                ensure!(
                    Arc::ptr_eq(&book()?, &reviewed),
                    "The library changed. Review it again."
                );
                self.save_catalog_zip(reviewed, w, cx);
            }
            Action::Export(as_project) => {
                let (_, preview) = selected()?;
                let name = if as_project {
                    &preview.project.name
                } else {
                    preview.show().name()
                };
                let safe = name
                    .chars()
                    .take(80)
                    .map(|c| {
                        if c.is_control() || "/\\|:*?\"<>".contains(c) {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect::<String>();
                let extension = if as_project { "project" } else { "show" };
                let prompt = cx.prompt_for_new_path(
                    &dirs::document_dir().unwrap_or_else(home),
                    Some(&format!("{safe}.{extension}")),
                );
                cx.spawn_in(w, async move |this, cx| {
                    let answer = prompt.await;
                    let _ = this.update_in(cx, |d, w, cx| {
                        match answer {
                            Ok(Ok(Some(mut path))) if !d.catalog.busy => {
                                if path.extension().is_none() {
                                    path.set_extension(extension);
                                }
                                d.catalog_worker(
                                    move || {
                                        export(&preview, &path, as_project)?;
                                        Ok(ResultPage::Exported(path))
                                    },
                                    w,
                                    cx,
                                );
                            }
                            Ok(Err(e)) => d.status = e.to_string(),
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }
}
