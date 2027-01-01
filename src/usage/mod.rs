//! Optional, per-profile audience usage history. Neither a document nor a
//! remote client can grant consent, read the ledger or export a report.
mod model;
mod paint;
mod panel;
mod report;
mod storage;
#[cfg(test)]
mod tests;
use crate::{Desk, Field, V, field, home, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PathPromptOptions, Window};
use model::{Entry, Filter, History, LIMIT, Rows};
pub(crate) use paint::{Ticket, observe};
pub(crate) use report::Format;
use std::sync::Arc;
use storage::Writer;

const PER_PAGE: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Toggle,
    Rehearsal,
    AllowApi,
    Scope,
    Filter,
    ResetFilter,
    Totals,
    ArchiveView,
    Archive,
    Restore,
    Page(usize),
    Export(Format),
    Import,
    Accept,
    Cancel,
    Retry,
    RetryOpen,
    KeepInMemory,
}

#[derive(Default)]
pub(crate) struct Panel {
    #[cfg(test)]
    probe: Option<Box<tests::Probe>>,
    log: Arc<History>,
    writer: Option<Writer>,
    error: String,
    loading: bool,
    enabled: bool,
    permission: Option<u64>,
    songs_only: bool,
    generation: u64,
    serial: u64,
    last_serial: u64,
    last: Option<String>,
    fields: Option<[Field; 3]>,
    filter: Filter,
    results: Vec<Arc<Entry>>,
    totals: Vec<(Arc<Entry>, usize)>,
    summary: bool,
    archived: bool,
    page: usize,
    importing: Option<Rows>,
    busy: bool,
    confirm: Option<Action>,
    revision: u64,
    exported: Option<(u64, bool)>,
    memory: bool,
}

impl Panel {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn flush(&self) -> Result<()> {
        if let Some(w) = &self.writer {
            w.flush()?;
        }
        Ok(())
    }
    pub(crate) fn boundary(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.last = None;
    }
    fn switch(&mut self, next: bool) {
        if self.enabled != next {
            self.boundary();
            self.enabled = next;
        }
    }
    fn accept_api(&mut self, session: u64, state: Option<bool>) -> Result<()> {
        ensure!(
            self.permission == Some(session) && self.writer.is_some(),
            "Allow API control in Song usage first"
        );
        self.switch(state.unwrap_or(!self.enabled));
        Ok(())
    }
    fn source(&self) -> &Rows {
        if self.archived {
            &self.log.archive
        } else {
            &self.log.all
        }
    }
    fn refresh(&mut self) {
        self.results = self.filter.select(self.source());
        self.results.sort_by_key(|v| std::cmp::Reverse(v.time));
        self.totals = model::summary(&self.results);
        self.page = 0;
        self.confirm = None;
    }
    fn save_log(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.exported = None;
        if let Some(w) = &self.writer {
            w.send(self.log.clone());
        }
        // Selection views are rebuilt only while the report is open.
    }
    fn confirm(&mut self, a: Action) -> bool {
        if self.confirm.take() == Some(a) {
            true
        } else {
            self.confirm = Some(a);
            false
        }
    }
}

pub(crate) fn parse_toggle(data: &V) -> Result<Option<bool>> {
    ensure!(
        data.as_object()
            .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "action" | "value"))),
        "Unexpected usage parameters"
    );
    match data.get("value") {
        None => Ok(None),
        Some(v) if v == true || v == "true" => Ok(Some(true)),
        Some(v) if v == false || v == "false" => Ok(Some(false)),
        _ => anyhow::bail!("Expected true or false"),
    }
}

impl Desk {
    pub(crate) fn toggle_api_usage(&mut self, state: Option<bool>) -> Result<()> {
        let session = self.api_generation();
        ensure!(
            !self.locked && self.page != "Edit" && self.api_running(),
            "API unavailable"
        );
        self.usage.accept_api(session, state)?;
        self.refresh_values(false);
        Ok(())
    }

    fn usage_fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.usage.fields = Some([
            field("", "Search by title, credit or CCLI", 1, w, cx),
            field("", "From YYYY-MM-DD", 1, w, cx),
            field("", "To YYYY-MM-DD", 1, w, cx),
        ]);
    }
    pub(crate) fn open_usage(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.usage.fields.is_none() {
            self.usage_fields(w, cx);
        }
        self.usage.confirm = None;
        if self.usage.writer.is_some() || self.usage.memory {
            self.usage.refresh();
            return;
        }
        if self.usage.loading {
            return;
        }
        self.usage.loading = true;
        let root = home();
        let work = cx
            .background_executor()
            .spawn(async move { Writer::open(&root) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |d, cx| {
                d.usage.loading = false;
                match result {
                    Ok((log, w)) => {
                        d.usage.writer = Some(w);
                        d.usage.log = log;
                        d.usage.error.clear();
                        d.usage.refresh();
                    }
                    Err(e) => d.usage.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn usage_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(
            self.page == "Usage" || a == Rehearsal,
            "Open Song usage first"
        );
        if a == RetryOpen {
            self.open_usage(w, cx);
            return Ok(());
        }
        let session = self.api_generation();
        let connected = self.api_running();
        let p = &mut self.usage;
        if p.confirm != Some(a) {
            p.confirm = None
        }
        if a == Rehearsal {
            p.permission = None;
            p.switch(false);
            self.refresh_values(false);
            return Ok(());
        }
        ensure!(p.writer.is_some() || p.memory, "Usage history unavailable");
        ensure!(
            !self.locked
                || matches!(
                    a,
                    Filter | ResetFilter | Totals | ArchiveView | Page(_) | Cancel
                ),
            "Unlock the desk first"
        );
        if p.memory {
            ensure!(
                matches!(
                    a,
                    Filter | ResetFilter | Totals | ArchiveView | Page(_) | Export(_) | Cancel
                ),
                "Export the remaining entries before restarting"
            );
        }
        match a {
            Toggle => {
                p.switch(!p.enabled);
                if !p.enabled {
                    p.permission = None;
                }
                self.refresh_values(false);
            }
            AllowApi => {
                ensure!(connected, "Start the local API first");
                p.permission = (p.permission != Some(session)).then_some(session);
            }
            Scope => {
                p.songs_only = !p.songs_only;
                p.boundary();
            }
            Filter => {
                let [q, from, to] = p.fields.as_ref().context("Open Song usage")?;
                p.filter = model::Filter::parse(&value(q, cx), &value(from, cx), &value(to, cx))?;
                p.refresh();
            }
            ResetFilter => {
                p.filter = Default::default();
                p.refresh();
                self.usage_fields(w, cx);
            }
            Totals => {
                p.summary = !p.summary;
                p.page = 0;
            }
            ArchiveView => {
                p.archived = !p.archived;
                p.refresh();
            }
            Page(i) => {
                ensure!(i < LIMIT / PER_PAGE, "Invalid usage page");
                p.page = i;
            }
            Archive => {
                ensure!(
                    !p.enabled && !p.archived && !p.busy,
                    "Pause logging and finish the report first"
                );
                let replace = p.log.archive.len() + p.log.all.len() > LIMIT;
                ensure!(
                    !replace || p.exported == Some((p.revision, true)),
                    "Export the full archive as JSON before replacing it"
                );
                if p.confirm(a) {
                    let log = Arc::make_mut(&mut p.log);
                    if replace {
                        log.archive.clear();
                    }
                    log.archive_all()?;
                    p.save_log();
                    p.refresh();
                    self.status = "Moved current history to the archive".into();
                }
            }
            Restore => {
                ensure!(
                    !p.enabled && p.archived && !p.busy,
                    "Pause logging and finish the report first"
                );
                if p.confirm(a) {
                    Arc::make_mut(&mut p.log).restore()?;
                    p.archived = false;
                    p.save_log();
                    p.refresh();
                    self.status = "Usage history restored".into();
                }
            }
            Export(format) => self.export_usage(format, cx)?,
            Import => self.import_usage(cx)?,
            Accept => {
                ensure!(!p.enabled && !p.busy, "Pause logging to import history");
                let count = Arc::make_mut(&mut p.log)
                    .merge(p.importing.as_ref().context("No import pending")?)?;
                p.importing = None;
                p.archived = false;
                p.save_log();
                p.refresh();
                self.status = format!("Imported {count} entries • exact repeats skipped");
            }
            Cancel => {
                p.confirm = None;
                p.importing = None;
            }
            Retry => p
                .writer
                .as_ref()
                .context("Usage storage unavailable")?
                .send(p.log.clone()),
            KeepInMemory => {
                ensure!(
                    p.writer.as_ref().is_some_and(Writer::failed),
                    "No storage failure"
                );
                if p.confirm(a) {
                    p.permission = None;
                    p.switch(false);
                    p.writer = None;
                    p.memory = true;
                    self.refresh_values(false);
                }
            }
            Rehearsal | RetryOpen => unreachable!(),
        }
        Ok(())
    }

    fn export_usage(&mut self, format: Format, cx: &mut Context<Self>) -> Result<()> {
        let p = &mut self.usage;
        ensure!(
            !p.busy && !p.results.is_empty(),
            "Choose nonempty results first"
        );
        let rows = p.results.clone();
        let count = rows.len();
        let all = rows.len() == p.source().len();
        let stamp = (p.revision, p.archived);
        let dir = dirs::document_dir().unwrap_or_else(home);
        let name = format!(
            "Song usage {}.{}",
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S"),
            format.extension()
        );
        let ask = cx.prompt_for_new_path(&dir, Some(&name));
        p.busy = true;
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = match ask.await {
                Ok(Ok(Some(path))) => {
                    Some(exec.spawn(async move { format.export(&rows, path) }).await)
                }
                Ok(Err(e)) => Some(Err(e)),
                _ => None,
            };
            let _ = this.update(cx, |d, cx| {
                d.usage.busy = false;
                if let Some(result) = result {
                    d.status = match result {
                        Ok(()) => {
                            if all && format == Format::Json && d.usage.revision == stamp.0 {
                                d.usage.exported = Some(stamp);
                            }
                            format!("Exported song usage • {count} entries")
                        }
                        Err(e) => format!("Report export failed • {e}"),
                    };
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    fn import_usage(&mut self, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            !self.usage.enabled && !self.usage.busy,
            "Pause logging before import"
        );
        let ask = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import FreeShow usage JSON".into()),
        });
        self.usage.busy = true;
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = match ask.await {
                Ok(Ok(Some(paths))) => Some(
                    exec.spawn(async move {
                        report::import(paths.first().context("Choose a usage log")?)
                    })
                    .await,
                ),
                Ok(Err(e)) => Some(Err(e)),
                _ => None,
            };
            let _ = this.update(cx, |d, cx| {
                d.usage.busy = false;
                match result {
                    Some(Ok(rows)) if d.page == "Usage" && !d.locked => {
                        d.usage.importing = Some(rows)
                    }
                    Some(Err(e)) => d.status = format!("Usage import failed • {e}"),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
