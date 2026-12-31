//! Native iCalendar exchange. Import has no authority to create operator
//! commands. UIDs identify imported events, never shows, timers or local IDs.
mod read;
mod recurrence;
#[cfg(test)]
mod tests;
mod write;

use super::{Desk, Planner, model::*};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, PathPromptOptions};
pub use recurrence::Series;
use std::{collections::HashMap, path::PathBuf};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_EVENTS: usize = 5000;
fn load(path: PathBuf) -> Result<Vec<Event>> {
    ensure!(
        crate::show::local_file(&path),
        "Choose a local calendar file"
    );
    ensure!(
        path.metadata()?.len() <= MAX_BYTES as u64,
        "Calendar exceeds 8 MiB"
    );
    read::decode(&std::fs::read(path)?)
}
fn merge(library: &mut Library, events: Vec<Event>) -> (usize, usize) {
    let positions = library
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| (write::uid(e), i))
        .collect::<HashMap<_, _>>();
    let mut added = 0;
    let mut updated = 0;
    for mut event in events {
        if let Some(&i) = positions.get(&write::uid(&event)) {
            if library.events[i].source.is_none() {
                continue;
            }
            event.id = library.events[i].id.clone();
            library.events[i] = event;
            updated += 1;
        } else {
            library.events.push(event);
            added += 1;
        }
    }
    library.events.sort_by_key(|e| e.from);
    (added, updated)
}
impl Planner {
    fn import_events(&mut self, events: Vec<Event>) -> Result<String> {
        ensure!(
            self.event_form.is_none(),
            "Finish the event edit before importing"
        );
        let now = now();
        let date = events
            .iter()
            .filter_map(|e| e.next(now))
            .min()
            .or_else(|| events.iter().map(|e| e.from).min())
            .context("No events")?
            .date();
        let mut counts = (0, 0);
        self.update(|library| counts = merge(library, events))?;
        self.day = date;
        Ok(format!(
            "{} added • {} updated • Imported events have no actions",
            counts.0, counts.1
        ))
    }
}
impl Desk {
    pub(super) fn import_calendar(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import calendar (.ics)".into()),
        });
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let parsed = match rx.await {
                Ok(Ok(Some(paths))) => {
                    exec.spawn(async move {
                        load(
                            paths
                                .into_iter()
                                .next()
                                .context("Choose an iCalendar file")?,
                        )
                    })
                    .await
                }
                Ok(Err(e)) => Err(e),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = parsed
                    .and_then(|events| {
                        ensure!(!d.locked, "Unlock output before importing a calendar");
                        d.planner.import_events(events)
                    })
                    .unwrap_or_else(|e| format!("Calendar import failed • {e:#}"));
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn export_calendar(&self, cx: &mut Context<Self>) -> Result<()> {
        let events = self.planner.library.events.clone();
        ensure!(!events.is_empty(), "No events to export");
        let rx = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(crate::home),
            Some("FreeShow.ics"),
        );
        let exec = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let status = match rx.await {
                Ok(Ok(Some(mut path))) => {
                    if path.extension().is_none() {
                        path.set_extension("ics");
                    }
                    exec.spawn(async move {
                        write::encode(&events).and_then(|data| crate::show::save(&path, &data))
                    })
                    .await
                    .map_or_else(|e| e.to_string(), |_| "Calendar exported".into())
                }
                Ok(Err(e)) => e.to_string(),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = status;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
