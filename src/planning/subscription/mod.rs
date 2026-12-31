//! Session-only calendar subscriptions. Only the Calendar editor can
//! initiate one network transfer, separately from applying the reviewed data.
use super::{Desk, Event, Field, Planner, ical, model};
use anyhow::{Result, ensure};
use client::Link;
use gpui::{AppContext, Context, Window};
use gpui_component::input::InputState;
use review::{Review, Source};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

mod client;
mod review;
#[cfg(test)]
mod tests;
mod view;

const LIMIT: usize = 8;
const PAGE: usize = 12;
#[derive(Debug, Clone, Copy)]
pub enum Command {
    Open,
    Close,
    Cancel,
    Prepare,
    Refresh(usize),
    Forget(usize),
    Download,
    Apply,
    Turn(bool),
    Cleanup,
}
#[derive(Default)]
enum Stage {
    #[default]
    Closed,
    Input(Field),
    Confirm(Arc<Link>),
    Busy(Arc<AtomicBool>),
    Check(Box<Review>),
}
#[derive(Default)]
pub(super) struct Feeds {
    sources: Vec<Source>,
    stage: Stage,
}
impl Drop for Feeds {
    fn drop(&mut self) {
        self.close();
    }
}
impl Feeds {
    pub(super) fn opened(&self) -> bool {
        !matches!(self.stage, Stage::Closed)
    }
    fn close(&mut self) {
        if let Stage::Busy(token) = &self.stage {
            token.store(true, Ordering::Release);
        }
        // Dropping the entire masked field discards its input undo stack.
        self.stage = Stage::Closed;
    }
    fn input(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        self.close();
        self.stage = Stage::Input(cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("https://… or webcal://…")
                .masked(true)
                .validate(|text, _| text.len() <= client::MAX_LINK)
        }));
    }
    fn find(&self, link: &Link) -> Option<usize> {
        self.sources.iter().position(|s| s.link.same(link))
    }
    fn remember(&mut self, feed: Source) {
        if let Some(i) = self.find(&feed.link) {
            self.sources[i] = feed;
        } else {
            self.sources.push(feed);
        }
    }
    fn active(&self, token: &Arc<AtomicBool>) -> bool {
        !token.load(Ordering::Acquire)
            && matches!(&self.stage,Stage::Busy(existing) if Arc::ptr_eq(existing,token))
    }
}

impl Planner {
    fn apply_feed(&mut self) -> Result<String> {
        let Stage::Check(review) = &self.feeds.stage else {
            anyhow::bail!("Review the calendar changes first")
        };
        ensure!(
            self.load_error.is_none() && self.event_form.is_none(),
            "Finish editing the calendar first"
        );
        review.verify(&self.library, &self.imported)?;
        let Stage::Check(review) = std::mem::take(&mut self.feeds.stage) else {
            unreachable!()
        };
        let [added, changed, _, _] = review.counts;
        let removed = review.removed();
        let date = review.changes.iter().find_map(|op| match *op {
            review::Change::Add(i) | review::Change::Update(_, i) => {
                Some(review.after.events[i].from.date())
            }
            _ => None,
        });
        let (prepared, source) = review.prepare();
        if added + changed + removed != 0 {
            self.update(move |library| *library = prepared)?;
            if let Some(day) = date {
                self.day = day;
            }
        }
        self.feeds.remember(source);
        Ok(format!(
            "{added} new • {changed} updated • {removed} removed • No automated actions"
        ))
    }
}
impl Desk {
    pub(crate) fn calendar_feed_guard(&mut self) {
        if self.page != "Calendar" || self.locked || self.planner.event_form.is_some() {
            self.planner.feeds.close();
        }
    }
    pub(super) fn feed_command(
        &mut self,
        cmd: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Command::*;
        ensure!(
            self.page == "Calendar" && !self.locked,
            "Open Calendar and unlock output first"
        );
        ensure!(
            self.planner.load_error.is_none() && self.planner.event_form.is_none(),
            "Finish editing the calendar before importing"
        );
        let feeds = &mut self.planner.feeds;
        match cmd {
            Open | Cancel => feeds.input(w, cx),
            Close => feeds.close(),
            Prepare => {
                let Stage::Input(field) = &feeds.stage else {
                    anyhow::bail!("Enter a new calendar link")
                };
                let text = Zeroizing::new(crate::value(field, cx));
                let link = Link::parse(&text)?;
                ensure!(
                    feeds.sources.len() < LIMIT || feeds.find(&link).is_some(),
                    "Forget one of the eight session links first"
                );
                feeds.stage = Stage::Confirm(Arc::new(link));
            }
            Refresh(i) | Forget(i) => {
                ensure!(
                    matches!(feeds.stage, Stage::Input(_)) && i < feeds.sources.len(),
                    "Calendar link unavailable"
                );
                if matches!(cmd, Refresh(_)) {
                    feeds.stage = Stage::Confirm(feeds.sources[i].link.clone());
                } else {
                    feeds.sources.remove(i);
                    self.status = "Session link forgotten. Existing events were kept.".into();
                }
            }
            Download => self.download_feed(cx)?,
            Apply => {
                self.status = self.planner.apply_feed()?;
                let tick = self.planner.tick();
                self.planner.refresh(&mut self.screen, tick);
            }
            Turn(_) | Cleanup => {
                let Stage::Check(review) = &mut feeds.stage else {
                    anyhow::bail!("No calendar review open")
                };
                match cmd {
                    Turn(true) => {
                        review.page =
                            (review.page + 1).min(review.changes.len().saturating_sub(1) / PAGE)
                    }
                    Turn(false) => review.page = review.page.saturating_sub(1),
                    _ => review.cleanup = !review.cleanup,
                }
            }
        }
        Ok(())
    }
    fn download_feed(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let feeds = &mut self.planner.feeds;
        let Stage::Confirm(link) = &feeds.stage else {
            anyhow::bail!("Confirm the calendar provider first")
        };
        let link = link.clone();
        let previous = feeds
            .find(&link)
            .map(|i| feeds.sources[i].owned.clone())
            .unwrap_or_default();
        let before = self.planner.library.clone();
        let token = Arc::new(AtomicBool::new(false));
        feeds.stage = Stage::Busy(token.clone());
        let cancel = token.clone();
        let worker = cx.background_executor().spawn(async move {
            let events = client::download(&link, &cancel)?;
            ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
            Review::new(link, before, previous, events)
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |d, cx| {
                d.calendar_feed_guard();
                if !d.planner.feeds.active(&token) {
                    return;
                }
                match result {
                    Ok(review) => d.planner.feeds.stage = Stage::Check(Box::new(review)),
                    Err(e) => {
                        d.planner.feeds.close();
                        d.status = format!("Calendar feed • {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
