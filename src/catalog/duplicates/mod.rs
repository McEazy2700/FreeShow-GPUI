//! A local copy review. Commands only propose selections until the operator
//! explicitly confirms the list. No action here is exposed to a controller.
mod model;
mod panel;
#[cfg(test)]
mod tests;
use super::{Book, Context, Desk, Filter, Window};
use anyhow::{Context as _, Result, ensure};
use model::Review;
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

type Picked = BTreeSet<usize>;
const PAGE: usize = 6;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preset {
    Matching,
    Modified,
    Created,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Start,
    Close,
    Suggest(Preset),
    Clear,
    Group(usize),
    Page(usize),
    Toggle(usize),
    Inspect(usize, usize),
    Back,
    Review,
    Confirm,
}
pub(super) struct Session {
    book: Arc<Book>,
    stop: Arc<AtomicBool>,
    review: Option<Arc<Review>>,
    picked: Picked,
    group: usize,
    page: usize,
    inspect: Option<(usize, usize)>,
    confirm: Option<Vec<(usize, usize)>>,
}
impl Session {
    fn new(book: Arc<Book>) -> Self {
        Self {
            book,
            stop: Default::default(),
            review: None,
            picked: Picked::default(),
            group: 0,
            page: 0,
            inspect: None,
            confirm: None,
        }
    }
    fn active(&self, book: Option<&Arc<Book>>) -> bool {
        book.is_some_and(|b| Arc::ptr_eq(b, &self.book))
    }
    fn apply(&mut self, action: Action) -> Result<()> {
        let review = self
            .review
            .as_ref()
            .context("Wait for the scan to finish")?;
        if self.confirm.is_some() {
            match action {
                Action::Back => {
                    self.confirm = None;
                    self.page = 0;
                }
                Action::Page(i) => self.page = i,
                _ => anyhow::bail!("Return to selection first"),
            }
            return Ok(());
        }
        match action {
            Action::Suggest(mode) => self.picked = review.suggest(mode)?,
            Action::Clear => self.picked.clear(),
            Action::Group(i) => {
                ensure!(i < review.groups.len(), "Missing group");
                self.group = i;
                self.page = 0;
                self.inspect = None;
            }
            Action::Page(i) => {
                self.page = i;
                self.inspect = None;
            }
            Action::Toggle(i) => review.toggle(&mut self.picked, self.group, i)?,
            Action::Inspect(i, page) => self.inspect = Some((i, page)),
            Action::Back => self.inspect = None,
            Action::Review => {
                ensure!(!self.picked.is_empty(), "Select copies to archive");
                let mut list = Vec::with_capacity(self.picked.len());
                for (g, group) in review.groups.iter().enumerate() {
                    for (i, row) in group.rows.iter().enumerate() {
                        if self.picked.contains(&row.index) {
                            list.push((g, i));
                        }
                    }
                }
                ensure!(list.len() == self.picked.len(), "Review changed");
                self.confirm = Some(list);
                self.inspect = None;
                self.page = 0;
            }
            _ => anyhow::bail!("Review this selection first"),
        }
        Ok(())
    }
}

impl Desk {
    fn current_review(&self, stop: &Arc<AtomicBool>) -> bool {
        self.page == "Library"
            && !self.migration_visible()
            && !stop.load(Ordering::Relaxed)
            && self
                .catalog
                .duplicates
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(stop, &s.stop) && s.active(self.catalog.book.as_ref()))
    }
    fn scan_duplicates(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let c = &mut self.catalog;
        let book = c.book.clone().context("Select a library")?;
        ensure!(
            !c.filter.service && c.preview.is_none(),
            "Return to library shows"
        );
        let scope = c.filter.clone();
        let session = Session::new(book.clone());
        let stop = session.stop.clone();
        c.zip_review = None;
        c.duplicates = Some(session);
        c.busy = true;
        let token = stop.clone();
        let work = cx
            .background_executor()
            .spawn(async move { model::scan(&book, scope, &token) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |d, _, cx| {
                d.catalog.busy = false;
                if !d.current_review(&stop) {
                    d.catalog.duplicates = None;
                } else {
                    match result {
                        Err(e) => {
                            d.catalog.duplicates = None;
                            d.status = format!("Duplicate review stopped • {e:#}");
                        }
                        Ok(result) => {
                            if let Some(s) = &mut d.catalog.duplicates {
                                s.review = Some(Arc::new(result));
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    fn confirm_duplicates(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let s = self
            .catalog
            .duplicates
            .as_mut()
            .context("Review duplicates first")?;
        ensure!(
            !self.locked && s.active(self.catalog.book.as_ref()),
            "Unlock the desk and review the current library"
        );
        let list = s
            .confirm
            .take()
            .context("Review the selection before archiving")?;
        let review = s.review.clone().context("Review duplicates first")?;
        let reviewed = list
            .into_iter()
            .map(|(g, i)| review.groups[g].rows[i].index)
            .collect::<Picked>();
        ensure!(
            s.picked == reviewed && !reviewed.is_empty(),
            "Selection changed"
        );
        let book = s.book.clone();
        let count = reviewed.len();
        let stop = s.stop.clone();
        let token = stop.clone();
        self.catalog.busy = true;
        let work = cx
            .background_executor()
            .spawn(async move { review.stage(&book, &reviewed, &token) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |d, w, cx| {
                d.catalog.busy = false;
                let apply = || -> Result<()> {
                    ensure!(
                        !d.locked && d.current_review(&stop),
                        "Review closed or desk locked"
                    );
                    let (next, write) = result?;
                    write.publish()?;
                    d.archived_library(Arc::new(next), w, cx);
                    Ok(())
                };
                d.status = match apply() {
                    Ok(()) => format!("Archived {count} • restore from Archived and private"),
                    Err(e) => format!("Library unchanged • {e:#}"),
                };
                d.catalog.duplicates = None;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(super) fn duplicate_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "Library" && !self.migration_visible(),
            "Open the library first"
        );
        if matches!(action, Action::Close) {
            if let Some(s) = self.catalog.duplicates.take() {
                s.stop.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        ensure!(!self.catalog.busy, "Library is busy");
        if matches!(action, Action::Start) {
            return self.scan_duplicates(w, cx);
        }
        if matches!(action, Action::Confirm) {
            return self.confirm_duplicates(w, cx);
        }
        let c = &mut self.catalog;
        let s = c.duplicates.as_mut().context("Review duplicates first")?;
        ensure!(s.active(c.book.as_ref()), "Review the current library");
        s.apply(action)
    }
}
