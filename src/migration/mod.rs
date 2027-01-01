//! Guided FreeShow migration. This module is a child of catalog so it reuses
//! the existing show validator, dependency resolver and library snapshot.
mod backup;
mod general;
mod inspect;
mod panel;
#[path = "../s3/review.rs"]
pub(crate) mod s3_review;
#[cfg(test)]
mod tests;
use super::{Book, Context, Desk, Field, ResultPage, Window, field, root, store, value};
use crate::show::{ext, id, local_file, string};
use anyhow::{Context as _, Result, ensure};
use gpui::PathPromptOptions;
pub(super) use inspect::{Kind, Report};
use serde_json::{Value as V, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Backup,
    DefaultFolder,
    Cancel,
    Confirm,
    Report,
    Library,
    Folder(Option<usize>),
    More(usize),
    Install(usize),
    Language,
    General,
    View,
}
#[derive(Default)]
pub(super) struct Wizard {
    pub(super) pending: Option<Prepared>,
    name: Option<Field>,
    report: bool,
    page: usize,
}
pub(super) struct Prepared {
    pub(super) _stage: tempfile::TempDir,
    pub(super) book: Book,
}
fn source_root(path: &Path) -> PathBuf {
    if path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("Config") || n.eq_ignore_ascii_case("Shows"))
        && let Some(parent) = path.parent()
        && store::folder(&parent.join("Shows"))
    {
        return parent.to_owned();
    }
    path.to_owned()
}
impl Prepared {
    fn inspect(root: &Path, source: &Path) -> Result<Self> {
        ensure!(
            local_file(source)
                && !source
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir)),
            "Choose a local library folder or backup"
        );
        fs::create_dir_all(root)?;
        let stage = tempfile::Builder::new()
            .prefix("inspect-")
            .tempdir_in(root)?;
        let extracted = stage.path().join("backup");
        let library = if store::folder(source) {
            let dir = source_root(source);
            if dir.join("SHOWS_CONTENT.json").is_file()
                || dir.join("SYNCED_SETTINGS.json").is_file()
                || (store::folder(&dir.join("SHOWS"))
                    && !store::folder(&dir.join("Config"))
                    && dir.join("PROJECTS.json").is_file())
            {
                backup::directory(&dir, &extracted)?;
                extracted
            } else {
                dir
            }
        } else {
            ensure!(ext(source) == "zip", "Select a FreeShow backup ZIP");
            futures::executor::block_on(backup::unpack(source, &extracted))?;
            extracted
        };
        let (_, cfg) = store::layout(&library)?;
        let mut book = Book::scan(stage.path(), &library)?;
        let report = Report::inspect(&book, &cfg, &library)?;
        book.source = source.to_owned();
        book.name = source_root(source)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(64)
            .collect();
        book.migration = Some(report);
        Ok(Self {
            _stage: stage,
            book,
        })
    }
    fn publish(mut self, root: &Path, name: &str) -> Result<Book> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control),
            "Use a library name up to 128 bytes"
        );
        self.book.name = name.into();
        self.book.persist()?;
        let destination = root.join(id());
        ensure!(!destination.try_exists()?, "Choose another library name");
        fs::rename(&self.book.dir, &destination).context("Could not install reviewed library")?;
        self.book.dir = destination;
        Ok(self.book)
    }
}
impl Desk {
    pub(super) fn review_library(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        if self.catalog.busy || self.catalog.migration.pending.is_some() {
            return;
        }
        self.status = "Checking FreeShow documents…".into();
        self.catalog_worker(
            move || Prepared::inspect(&root(), &path).map(ResultPage::Review),
            w,
            cx,
        );
        cx.notify();
    }
    pub(super) fn migration_review(
        &mut self,
        pending: Prepared,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let c = &mut self.catalog;
        c.migration.name = Some(field(&pending.book.name, "Library name", 1, w, cx));
        c.migration.pending = Some(pending);
        c.migration.page = 0;
        c.migration.report = true;
        self.status = "Review the temporary snapshot before adding it".into();
    }
    pub(super) fn install_migrated(
        &mut self,
        kind: Kind,
        doc: V,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "Library" && self.catalog.migration.report,
            "Resource import cancelled after leaving the report"
        );
        match kind {
            Kind::Theme => self.import_themes(vec![doc], w, cx)?,
            Kind::Stage => {
                self.designer.install_migrated_stage(&doc)?;
                self.status = "Stage layout added • current output unchanged".into();
            }
            Kind::Overlay => {
                let card: crate::overlays::Card =
                    serde_json::from_value(json!({"key":id(),"document":doc}))?;
                self.checkpoint();
                self.selection.project.overlays.push(card);
                self.writer.enqueue(self.project());
                self.status = "Overlay copied to this project".into();
            }
            Kind::Template => self.install_migrated_template(doc, w, cx)?,
        }
        Ok(())
    }
    pub(super) fn migration_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let c = &mut self.catalog;
        ensure!(!c.busy, "Library is busy");
        ensure!(
            c.migration.pending.is_none()
                || matches!(a, Action::Confirm | Action::Cancel | Action::More(_)),
            "Finish reviewing the library"
        );
        match a {
            Action::Backup => {
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Check FreeShow backup ZIP".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let response = prompt.await;
                    let _ = this.update_in(cx, |d, w, cx| {
                        match response {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    d.review_library(path, w, cx)
                                }
                            }
                            Ok(Err(e)) => d.status = e.to_string(),
                            _ => (),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::DefaultFolder => {
                let path = dirs::document_dir()
                    .context("Choose a folder manually")?
                    .join("FreeShow");
                ensure!(
                    store::folder(&path),
                    "No Documents/FreeShow folder. Choose a folder manually"
                );
                self.review_library(path, w, cx);
            }
            Action::Cancel => {
                let pending = c.migration.pending.take();
                c.migration = Wizard::default();
                cx.background_executor()
                    .spawn(async move { drop(pending) })
                    .detach();
                self.status = "Import cancelled • no library added".into();
            }
            Action::Confirm => {
                let title = value(
                    c.migration.name.as_ref().context("Choose a library name")?,
                    cx,
                );
                ensure!(
                    !title.trim().is_empty()
                        && title.trim().len() <= 128
                        && !title.chars().any(char::is_control),
                    "Use a library name up to 128 bytes"
                );
                let pending = c.migration.pending.take().context("Check a folder first")?;
                c.migration = Wizard::default();
                self.status = "Adding library…".into();
                self.catalog_worker(
                    move || {
                        let mut sources = Book::list(&root())?;
                        let book = pending.publish(&root(), &title)?;
                        sources.push((book.dir.clone(), book.name.clone()));
                        Ok(ResultPage::Collection(sources, Some(book)))
                    },
                    w,
                    cx,
                );
            }
            Action::Report => {
                c.migration.report = true;
                c.migration.page = 0;
            }
            Action::Library => c.migration.report = false,
            Action::More(n) => c.migration.page = n,
            Action::Folder(index) => {
                c.filter.folder = index;
                c.migration.page = 0;
                self.catalog_query(w, cx);
            }
            Action::Install(i) => {
                let b = c.book.clone().context("Choose a library")?;
                let kind = b
                    .migration
                    .as_ref()
                    .and_then(|r| r.assets.get(i))
                    .context("Missing asset")?
                    .kind;
                self.catalog_worker(
                    move || {
                        let data =
                            store::bytes(&b.dir.join(format!("item-{i}.json")), 8 * 1024 * 1024)?;
                        Ok(ResultPage::Install(kind, serde_json::from_slice(&data)?))
                    },
                    w,
                    cx,
                );
            }
            Action::General => {
                ensure!(
                    !self.locked,
                    "Unlock output before changing presenter shortcuts"
                );
                let report = c
                    .book
                    .as_ref()
                    .and_then(|b| b.migration.as_ref())
                    .context("No settings in this snapshot")?;
                ensure!(
                    !report.general.summary().is_empty(),
                    "No general settings available"
                );
                let mut prefs = self.prefs.clone();
                report.general.apply(&mut prefs);
                prefs.save()?;
                self.prefs = prefs;
                self.status = "Applied general operator settings".into();
            }
            Action::View | Action::Language => {
                let b = c.book.clone().context("Choose a library")?;
                let report = b
                    .migration
                    .as_ref()
                    .context("No settings in this snapshot")?;
                if matches!(a, Action::Language) {
                    crate::locale::select(
                        report.language.as_deref().context("Unsupported language")?,
                        w,
                        cx,
                    )?;
                    self.status = "Operator language updated".into();
                } else {
                    let mut prefs = self.prefs.clone();
                    if let Some(mode) = report.mode {
                        prefs.mode = mode;
                    }
                    if let Some(sizes) = report.panes.as_object() {
                        let mut panes = serde_json::to_value(prefs.panes)?;
                        for (key, v) in sizes {
                            panes[key] = v.clone();
                        }
                        prefs.panes = serde_json::from_value(panes)?;
                    }
                    prefs.save()?;
                    self.prefs = prefs;
                    if let Some(cols) = report.columns.filter(|n| (1..=8).contains(n)) {
                        self.checkpoint();
                        self.selection.project.cols = cols;
                        self.writer.enqueue(self.project());
                    }
                    self.reveal();
                    self.status = "Applied slide view and panel sizes".into();
                }
            }
        }
        Ok(())
    }
}
