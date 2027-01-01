use super::*;
use crate::api::archive::{Install, Source as Kind, Stage, Target};

impl Desk {
    fn archive_book(&self) -> Option<&Arc<Book>> {
        if self.page != "Show"
            || self.drawer != "Shows"
            || self.locked
            || self.pool.busy
            || self.catalog.busy
            || self.pool.search.is_some()
        {
            return None;
        }
        let Source::Library(book) = self.pool.source.as_ref()? else {
            return None;
        };
        Arc::ptr_eq(book, self.catalog.book.as_ref()?).then_some(book)
    }

    pub(crate) fn library_archive_target(&self) -> Option<Target> {
        if self.project_home_visible() || self.pool.results.marked.len() != 1 || self.pool.confirm {
            return None;
        }
        let book = self.archive_book()?;
        let row = *self.pool.results.marked.first()?;
        let i = *self.pool.results.ids.get(row)?;
        let item = book.entries.get(i)?;
        if item.private || item.locked || item.archived != self.pool.options.archived {
            return None;
        }
        Some(Target {
            source: Kind::Show,
            id: item.key.clone(),
            name: item.title.clone(),
            archive: !item.archived,
            revision: self.pool.choice,
        })
    }

    pub(in crate::catalog) fn archived_library(
        &mut self,
        next: Arc<Book>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.catalog.duplicates = None;
        self.catalog.zip_review = None;
        self.catalog.book = Some(next.clone());
        self.catalog_query(w, cx);
        if matches!(self.pool.source, Some(Source::Library(_))) {
            self.pool.source = Some(Source::Library(next));
            self.pool_query(w, cx);
        } else if self.pool.waiting {
            self.pool_loaded(w, cx);
        }
    }

    pub(crate) fn stage_library_archive(&self, t: &Target, preview: bool) -> Result<Stage> {
        ensure!(
            self.library_archive_target().as_ref() == Some(t),
            "Selection changed"
        );
        let book = self
            .archive_book()
            .context("Choose a local library")?
            .clone();
        let i = self.pool.results.selected(None)?[0];
        let on = t.archive;
        Ok(Box::new(move || {
            book.check_remote_archive(i, on)?;
            if preview {
                return Ok(None);
            }
            let (next, write) = book.stage_archive(&[i], on)?;
            let next = Arc::new(next);
            let install: Install = Box::new(move |d, w, cx| d.archived_library(next, w, cx));
            Ok(Some((write, install)))
        }))
    }

    pub(super) fn pool_archive(
        &mut self,
        choice: u64,
        on: bool,
        confirmed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            choice == self.pool.choice && self.pool.options.archived != on,
            "Choose the copies again"
        );
        let book = self
            .archive_book()
            .context("Choose a local library and unlock the desk")?
            .clone();
        let rows = self.pool.results.selected(None)?;
        ensure!(
            rows.len() <= 1000
                && rows.iter().all(|&i| book
                    .entries
                    .get(i)
                    .is_some_and(|e| !e.locked && !e.private && e.archived != on)),
            "Choose up to 1,000 unlocked public copies"
        );
        let count = rows.len();
        if !confirmed {
            self.pool.confirm = true;
            let verb = if on { "Archive" } else { "Restore" };
            self.status = format!(
                "{verb} {count} in this library? Saved services and original files stay unchanged."
            );
            return Ok(());
        }
        ensure!(self.pool.confirm, "Review this selection first");
        self.pool.selection_changed();
        self.catalog.busy = true;
        let task = cx
            .background_executor()
            .spawn(async move { book.stage_archive(&rows, on) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |d, w, cx| {
                d.catalog.busy = false;
                let apply = || -> Result<()> {
                    ensure!(
                        d.pool.choice == choice.wrapping_add(1) && d.archive_book().is_some(),
                        "Selection or desk changed"
                    );
                    let (next, write) = result?;
                    write.publish()?;
                    d.archived_library(Arc::new(next), w, cx);
                    Ok(())
                };
                d.status = match apply() {
                    Ok(()) => {
                        let verb = if on { "Archived" } else { "Restored" };
                        let noun = if count == 1 { "copy" } else { "copies" };
                        format!("{verb} {count} library {noun}")
                    }
                    Err(e) => format!("Library unchanged • {e}"),
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
