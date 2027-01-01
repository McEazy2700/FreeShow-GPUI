//! Session-only, operator-approved sources. A document can reference a name,
//! but can never select a file, provide a URL or start a refresh.
mod client;
mod view;

use crate::{Desk, Field, field, value};
use anyhow::{Context as _, Result, ensure};
use client::{Input, Link};
use gpui::{App, AppContext, ClipboardItem, Context, PathPromptOptions, Window};
use gpui_component::input::InputState;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Stop = Arc<AtomicBool>;
#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Add,
    Cancel,
    File,
    Address(bool),
    Read,
    Publish,
    Refresh(usize),
    Copy(usize),
    Remove(usize),
    Period(usize),
    Confirm(usize, u64),
    Forget(usize),
    Browse(bool),
}

struct Form {
    name: Field,
    url: Field,
    count: Field,
    divider: Field,
}
impl Form {
    fn config(&self, rss: bool, cx: &App) -> Result<Config> {
        let name = value(&self.name, cx);
        let divider = value(&self.divider, cx);
        let count = if rss {
            value(&self.count, cx)
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|x| (1..=100).contains(x))
                .context("Choose 1 to 100 headlines")?
        } else {
            4096
        };
        Config::new(&name, &divider, count, rss)
    }
}

#[derive(Clone)]
struct Config {
    key: String,
    divider: String,
    count: usize,
}
impl Config {
    fn new(name: &str, divider: &str, count: usize, rss: bool) -> Result<Self> {
        let name = name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("_")
            .to_lowercase();
        ensure!(
            !name.is_empty()
                && name.len() <= 96
                && name.chars().all(|c| c.is_alphanumeric() || c == '_'),
            "Use letters, numbers, spaces and underscores for the field name"
        );
        let key = format!("{}_{name}", if rss { "rss" } else { "txt" });
        let divider = match divider {
            "" if rss => " | ",
            "" | "\\n" | "<br>" => "\n",
            _ => divider,
        };
        ensure!(divider.len() <= 64, "Use a separator of up to 64 bytes");
        Ok(Self {
            key,
            divider: divider.into(),
            count,
        })
    }
    fn rows(&self, mut lines: Vec<String>) -> Result<Vec<String>> {
        lines.truncate(self.count);
        let mut joined = String::new();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                joined.push_str(&self.divider);
            }
            ensure!(
                line.len() <= 65536 - joined.len().min(65536) && joined.len() <= 65536,
                "Joined text exceeds 64 KiB"
            );
            joined.push_str(line);
        }
        lines.insert(0, joined);
        Ok(lines)
    }
}

#[derive(Clone)]
struct Source {
    config: Config,
    input: Input,
}
impl Source {
    fn label(&self) -> String {
        match &self.input {
            Input::File(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Input::Rss(l) | Input::Text(l) => l.host.clone(),
        }
    }
    fn read(&self, stop: &AtomicBool) -> Result<Vec<String>> {
        self.config.rows(client::read(&self.input, stop)?)
    }
}
struct Entry {
    source: Source,
    rows: Vec<String>,
    auto: Option<(Duration, Instant)>,
    pending: Option<Stop>,
    warning: bool,
}
impl Entry {
    fn stop(&mut self) {
        self.auto = None;
        if let Some(token) = self.pending.take() {
            token.store(true, Ordering::Release);
        }
    }
    fn finish(&mut self, token: &Stop, result: Result<Vec<String>>) -> bool {
        if !self.pending.as_ref().is_some_and(|p| Arc::ptr_eq(p, token)) {
            return false;
        }
        self.pending = None;
        match result {
            Ok(rows) => {
                self.warning = false;
                self.rows = rows;
            }
            Err(_) => {
                self.warning = true;
                self.stop();
            }
        }
        true
    }
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.stop();
    }
}
#[derive(Default)]
enum Stage {
    #[default]
    List,
    Form(Form),
    Picking,
    Confirm(Source),
    Busy,
    Review(Source, Vec<String>, usize),
    Auto(usize),
    Delete(usize),
}
#[derive(Default)]
pub(crate) struct Panel {
    entries: Vec<Entry>,
    stage: Stage,
    cancel: Option<Stop>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.close();
    }
}
impl Panel {
    fn close(&mut self) {
        if let Some(t) = self.cancel.take() {
            t.store(true, Ordering::Release);
        }
        self.stage = Stage::List;
    }
    fn busy(&mut self, stage: Stage) -> Stop {
        self.close();
        let token = Arc::new(AtomicBool::new(false));
        self.cancel = Some(token.clone());
        self.stage = stage;
        token
    }
    fn finish(&mut self, token: &Stop) -> bool {
        if !self.cancel.as_ref().is_some_and(|p| Arc::ptr_eq(token, p)) {
            return false;
        }
        self.cancel = None;
        self.stage = Stage::List;
        true
    }
    fn check(&self, config: &Config) -> Result<()> {
        ensure!(
            self.entries.len() < 16,
            "Remove a field before adding another"
        );
        ensure!(
            !self
                .entries
                .iter()
                .any(|e| e.source.config.key == config.key),
            "That field already exists. Refresh or remove it first."
        );
        Ok(())
    }
    pub(crate) fn resolve(&self, key: &str, slot: usize) -> Option<String> {
        let entry = self.entries.iter().find(|e| e.source.config.key == key)?;
        Some(entry.rows.get(slot).cloned().unwrap_or_default())
    }
    pub(crate) fn stop(&mut self) {
        self.close();
        for entry in &mut self.entries {
            entry.stop();
        }
    }
    pub(crate) fn guard(&mut self, open: bool, locked: bool) {
        if locked {
            self.stop();
        } else if !open {
            self.close();
        }
    }
}
impl Desk {
    pub(crate) fn feed_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.locked {
            return;
        }
        // One transfer at a time. Even a slow request cannot queue more work.
        if self.feeds.entries.iter().any(|e| e.pending.is_some()) {
            return;
        }
        let next = self
            .feeds
            .entries
            .iter_mut()
            .filter_map(|e| {
                let (_, due) = e.auto?;
                (due <= now).then_some((due, e))
            })
            .min_by_key(|(due, _)| *due);
        let Some((_, entry)) = next else {
            return;
        };
        let Some((interval, due)) = entry.auto.as_mut() else {
            return;
        };
        *due = now + *interval;
        let token = Arc::new(AtomicBool::new(false));
        entry.pending = Some(token.clone());
        let source = entry.source.clone();
        let worker = cx.background_executor().spawn(async move {
            let response = source.read(&token);
            (token, response)
        });
        cx.spawn(async move |this, cx| {
            let (token, result) = worker.await;
            let _ = this.update(cx, |d, cx| {
                if d.locked {
                    return;
                }
                if let Some(e) = d
                    .feeds
                    .entries
                    .iter_mut()
                    .find(|e| e.pending.as_ref().is_some_and(|p| Arc::ptr_eq(p, &token)))
                {
                    e.finish(&token, result);
                    if e.warning {
                        d.status = format!(
                            "{} refresh stopped. Last text retained.",
                            e.source.config.key
                        );
                    }
                    d.refresh_feed_values();
                    d.sync(cx);
                }
            });
        })
        .detach();
    }
    pub(crate) fn feed_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(
            self.page == "Feeds" && !self.locked,
            "Unlock the output to manage text feeds"
        );
        let p = &mut self.feeds;
        match action {
            Add => {
                p.close();
                p.stage = Stage::Form(Form {
                    name: field("", "Field name", 1, w, cx),
                    url: cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder("https://…")
                            .masked(true)
                            .validate(|s, _| s.len() <= 8192)
                    }),
                    count: field("5", "Entries", 1, w, cx),
                    divider: field("", "Default separator", 1, w, cx),
                });
            }
            Cancel => p.close(),
            File | Address(_) => {
                let Stage::Form(f) = &p.stage else {
                    return Ok(());
                };
                let config = f.config(matches!(action, Address(true)), cx)?;
                p.check(&config)?;
                if let Address(rss) = action {
                    let url = Link::parse(&value(&f.url, cx))?;
                    let input = if rss {
                        Input::Rss(url)
                    } else {
                        Input::Text(url)
                    };
                    p.stage = Stage::Confirm(Source { config, input });
                } else {
                    let token = p.busy(Stage::Picking);
                    let ask = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Review local text file".into()),
                    });
                    cx.spawn_in(w, async move |this, cx| {
                        let path = ask
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|files| files.into_iter().next());
                        let _ = this.update_in(cx, |d, _, cx| {
                            if !d.feeds.finish(&token) || d.locked || d.page != "Feeds" {
                                return;
                            }
                            if let Some(path) = path {
                                d.feeds.stage = Stage::Confirm(Source {
                                    config,
                                    input: Input::File(path),
                                });
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            Read => {
                let Stage::Confirm(source) = &p.stage else {
                    return Ok(());
                };
                let source = source.clone();
                let token = p.busy(Stage::Busy);
                let work = cx.background_executor().spawn(async move {
                    let response = source.read(&token);
                    (token, source, response)
                });
                cx.spawn(async move |this, cx| {
                    let (token, source, result) = work.await;
                    let _ = this.update(cx, |d, cx| {
                        if !d.feeds.finish(&token) || d.page != "Feeds" || d.locked {
                            return;
                        }
                        match result {
                            Ok(rows) => d.feeds.stage = Stage::Review(source, rows, 0),
                            Err(e) => d.status = format!("Text source • {e}"),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Browse(forward) => {
                if let Stage::Review(_, rows, page) = &mut p.stage {
                    *page = if forward {
                        (*page + 1).min(rows.len().saturating_sub(2) / 12)
                    } else {
                        page.saturating_sub(1)
                    };
                }
            }
            Publish => {
                let Stage::Review(source, rows, _) = std::mem::take(&mut p.stage) else {
                    return Ok(());
                };
                let key = &source.config.key;
                if let Some(entry) = p.entries.iter_mut().find(|e| &e.source.config.key == key) {
                    entry.stop();
                    entry.rows = rows;
                    entry.warning = false;
                } else {
                    p.check(&source.config)?;
                    p.entries.push(Entry {
                        source,
                        rows,
                        pending: None,
                        auto: None,
                        warning: false,
                    });
                }
                self.refresh_feed_values();
            }
            Refresh(i) | Period(i) | Copy(i) | Remove(i) | Confirm(i, _) | Forget(i) => {
                let entry = p.entries.get_mut(i).context("Field no longer exists")?;
                match action {
                    Refresh(_) => {
                        entry.stop();
                        p.stage = Stage::Confirm(entry.source.clone());
                    }
                    Period(_) if entry.auto.is_some() => entry.stop(),
                    Period(_) => p.stage = Stage::Auto(i),
                    Copy(_) => cx.write_to_clipboard(ClipboardItem::new_string(format!(
                        "{{{}}}",
                        entry.source.config.key
                    ))),
                    Remove(_) => p.stage = Stage::Delete(i),
                    Forget(_) if matches!(p.stage,Stage::Delete(n) if n==i) => {
                        p.entries.remove(i);
                        p.close();
                        self.refresh_feed_values();
                    }
                    Confirm(_, seconds) if matches!(p.stage,Stage::Auto(n) if n==i) => {
                        ensure!(
                            matches!(seconds, 15 | 60 | 300)
                                || seconds == 3 && matches!(entry.source.input, Input::File(_)),
                            "Choose a valid interval"
                        );
                        let interval = Duration::from_secs(seconds);
                        entry.auto = Some((interval, Instant::now() + interval));
                        p.close();
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cmd;
    fn source() -> Source {
        Source {
            config: Config::new("Venue notices", "", 5, false).unwrap(),
            input: Input::File("fixture.txt".into()),
        }
    }
    #[test]
    fn full_value_first_then_lines_with_bounded_separators() {
        let cfg = source().config;
        assert_eq!(cfg.key, "txt_venue_notices");
        assert_eq!(
            cfg.rows(vec!["A".into(), "".into(), "B".into()]).unwrap(),
            ["A\n\nB", "A", "", "B"]
        );
        let rss = Config::new("Nouvelles", "", 2, true).unwrap();
        assert_eq!(
            rss.rows(vec!["A".into(), "B".into(), "C".into()]).unwrap(),
            ["A | B", "A", "B"]
        );
        assert!(cfg.rows(vec!["a".repeat(65536), "".into()]).is_err());
        assert!(Config::new("Field#1", "", 1, false).is_err());
    }
    #[test]
    fn stopped_or_replaced_workers_do_not_republish() {
        let token = Arc::new(AtomicBool::new(false));
        let mut e = Entry {
            source: source(),
            rows: vec!["old".into()],
            pending: Some(token.clone()),
            auto: None,
            warning: false,
        };
        e.stop();
        assert!(token.load(Ordering::Acquire));
        assert!(!e.finish(&token, Ok(vec!["late".into()])));
        assert_eq!(e.rows, ["old"]);
        let current = Arc::new(AtomicBool::new(false));
        e.pending = Some(current.clone());
        assert!(!e.finish(&token, Ok(vec!["late".into()])));
        assert!(e.finish(&current, Err(anyhow::anyhow!("offline"))));
        assert!(e.warning && e.auto.is_none() && e.rows == ["old"]);
        let mut p = Panel::default();
        let a = p.busy(Stage::Picking);
        let b = p.busy(Stage::Busy);
        assert!(a.load(Ordering::Acquire) && !p.finish(&a));
        p.guard(false, false);
        assert!(!p.finish(&b));
    }
    impl Desk {
        pub(crate) fn exercise_feeds(
            &mut self,
            step: usize,
            w: &mut Window,
            cx: &mut Context<Self>,
        ) {
            use Action::*;
            let text = "{txt_venue_notices#2?None}";
            match step {
                0 => {
                    if self.locked {
                        self.handle(Cmd::Lock, w, cx);
                    }
                    self.handle(Cmd::Page("Feeds"), w, cx);
                    self.handle(Cmd::Feed(Add), w, cx);
                    let Stage::Form(form) = &self.feeds.stage else {
                        panic!("No form")
                    };
                    form.name
                        .update(cx, |f, cx| f.set_value("Venue notices", w, cx));
                    form.url.update(cx, |f, cx| {
                        f.set_value("https://example.invalid/private", w, cx)
                    });
                }
                1 => {
                    self.handle(Cmd::Feed(Address(false)), w, cx);
                    assert!(matches!(self.feeds.stage, Stage::Confirm(_)));
                    assert_eq!(self.dynamic_text(text), "None");
                }
                2 => {
                    let s = source();
                    let data = s
                        .config
                        .rows(vec!["Meet outside".into(), "{slide_notes}".into()])
                        .unwrap();
                    self.feeds.stage = Stage::Review(s, data, 0);
                    self.sync(cx);
                    assert_eq!(self.dynamic_text(text), "None");
                }
                3 => {
                    self.handle(Cmd::Feed(Publish), w, cx);
                    assert_eq!(self.dynamic_text(text), "{slide_notes}");
                    self.handle(Cmd::Feed(Period(0)), w, cx);
                }
                4 => {
                    self.handle(Cmd::Feed(Confirm(0, 3)), w, cx);
                    assert!(self.feeds.entries[0].auto.is_some());
                    self.handle(Cmd::Lock, w, cx);
                    assert!(self.feeds.entries[0].auto.is_none());
                    self.handle(Cmd::Lock, w, cx);
                    self.handle(Cmd::Feed(Remove(0)), w, cx);
                }
                _ => {
                    self.handle(Cmd::Feed(Forget(0)), w, cx);
                    assert_eq!(self.dynamic_text(text), "None");
                    self.handle(Cmd::Page("Show"), w, cx);
                }
            }
        }
    }
}
