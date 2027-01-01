//! Trusted loopback API. Only imported editions are eligible. A preview has
//! no project or output side effects. Playback uses the normal passage path.
use super::{
    Browser, Catalog, Desk, LIMIT, Tab, edition,
    saved::{Reading, Shelf},
    session,
};
use crate::{Project, Show, V, home, save};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Window};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Weak},
};
mod pending;
#[cfg(test)]
mod tests;

enum Command<'a> {
    Start {
        edition: Option<&'a str>,
        reference: &'a str,
        play: bool,
    },
    Move {
        back: bool,
    },
}
fn command(data: &V) -> Result<Command<'_>> {
    let fields = data.as_object().context("Invalid scripture action")?;
    match data["action"].as_str() {
        Some("start_scripture") => {
            ensure!(
                fields
                    .keys()
                    .all(|k| matches!(k.as_str(), "action" | "id" | "reference" | "play")),
                "Unexpected scripture field"
            );
            let edition = data
                .get("id")
                .map(|v| v.as_str().context("Invalid edition"))
                .transpose()?;
            ensure!(
                edition.is_none_or(|name| !name.trim().is_empty()
                    && name.len() <= 256
                    && !matches!(name, "." | "..")
                    && !name.contains(['/', '\\', ':', '{', '}'])
                    && !name.chars().any(char::is_control)),
                "Choose a local edition name"
            );
            let reference = data["reference"].as_str().context("Enter a reference")?;
            ensure!(
                !reference.trim().is_empty()
                    && reference.len() <= 512
                    && !reference.chars().any(char::is_control)
                    && !reference.contains(['/', '\\', '{', '}']),
                "Invalid scripture reference"
            );
            let play = data
                .get("play")
                .map(|v| v.as_bool().context("Play must be a boolean"))
                .transpose()?
                .unwrap_or(true);
            Ok(Command::Start {
                edition,
                reference,
                play,
            })
        }
        Some(action @ ("scripture_next" | "scripture_previous")) if fields.len() == 1 => {
            Ok(Command::Move {
                back: action == "scripture_previous",
            })
        }
        _ => bail!("Invalid scripture action"),
    }
}

/// This identity is assigned only to slides freshly generated from local text.
/// Never run actions in an imported show because its reference looks familiar.
#[derive(Default)]
pub(super) struct Transport {
    live: Option<Weak<Show>>,
    recent: Vec<(Reading, Weak<Show>)>,
}
impl Transport {
    pub(super) fn remember(&mut self, reading: &Reading, show: &Arc<Show>) {
        self.live = Some(Arc::downgrade(show));
        self.recent
            .retain(|(r, s)| r != reading && s.strong_count() > 0);
        if self.recent.len() >= 32 {
            self.recent.remove(0);
        }
        self.recent.push((reading.clone(), Arc::downgrade(show)));
    }
    fn cached(&self, reading: &Reading, p: &Project) -> Option<usize> {
        let (_, show) = self.recent.iter().find(|(r, _)| r == reading)?;
        p.shows.iter().position(|s| Arc::as_ptr(s) == show.as_ptr())
    }
}

fn writable(p: &Project) -> Result<()> {
    if let Some(data) = p.interchange_data.as_deref() {
        for record in [&data["manifest"], &data["manifest"]["project"]] {
            ensure!(
                (record.is_null() || record.is_object())
                    && ["locked", "readOnly", "gpuiProtected"]
                        .into_iter()
                        .all(|k| record.get(k).is_none_or(|v| v == false)),
                "Project is locked"
            );
        }
    }
    Ok(())
}

fn adjacent(rows: &BTreeSet<usize>, len: usize, back: bool) -> Result<BTreeSet<usize>> {
    let n = rows.len();
    ensure!(
        (1..=LIMIT).contains(&n) && rows.last().is_some_and(|&i| i < len),
        "Choose a passage first"
    );
    let range = if back {
        let end = *rows.first().unwrap();
        end.saturating_sub(n)..end
    } else {
        let start = rows.last().unwrap() + 1;
        start..start.saturating_add(n).min(len)
    };
    ensure!(!range.is_empty(), "End of the local edition");
    Ok(range.collect())
}

struct Passage {
    reading: Reading,
    show: Option<Show>,
    back: bool,
}
impl Passage {
    fn prepare(
        browser: &Browser,
        shelf: &Shelf,
        selected: BTreeSet<usize>,
        play: bool,
        back: bool,
    ) -> Result<Self> {
        let reading = shelf.reading(browser, &selected)?;
        // Do not make a remote request a way to resolve dynamic fields from
        // an untrusted Bible or expand an unbounded amount of text.
        let mut bytes = 0;
        for (edition, references) in [
            (browser.catalog.active.as_ref(), &reading.references),
            (browser.secondary.as_ref(), &reading.parallel),
        ] {
            let Some(edition) = edition else { continue };
            for reference in references {
                let index = edition
                    .locate(reference, None)
                    .context("Unknown scripture reference")?;
                let body = &edition.verses[index].1;
                bytes += body.len() + reference.len();
                ensure!(bytes <= 256 * 1024, "Choose a shorter reading");
                ensure!(
                    ![edition.name.as_str(), reference.as_str(), body.as_str()]
                        .iter()
                        .any(|s| s.contains(['{', '}'])),
                    "Use literal scripture text"
                );
            }
        }
        let show = play
            .then(|| browser.show_for(&reading, &selected))
            .transpose()?;
        Ok(Self {
            reading,
            show,
            back,
        })
    }
    fn start(browser: &Browser, shelf: &Shelf, reference: &str, play: bool) -> Result<Self> {
        let rows = browser
            .catalog
            .active
            .as_ref()
            .context("Import a local Bible first")?
            .passage_indices(reference)?;
        Self::prepare(browser, shelf, rows, play, false)
    }
    fn cue(&self, show: &Show) -> usize {
        if self.back {
            show.cues.len().saturating_sub(1)
        } else {
            0
        }
    }
}

impl Desk {
    fn scripture_available(&self, cx: &Context<Self>) -> Result<()> {
        ensure!(
            !self.locked && self.page != "Edit",
            "Scripture controls locked"
        );
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            !self.scripture.browser.pending_query,
            "Finish the pending scripture search"
        );
        Ok(())
    }
    pub(crate) fn api_scripture(
        &mut self,
        data: &V,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.scripture_available(cx)?;
        ensure!(!self.scripture.loading, "Scripture is loading");
        let library = &self.scripture;
        let browser = &library.browser;
        let active = browser.catalog.active.as_ref();
        let passage = match command(data)? {
            Command::Start {
                edition,
                reference,
                play,
            } => {
                if play {
                    writable(self.project())?
                }
                if active.is_none_or(|a| edition.is_some_and(|id| id != a.name)) {
                    if let Some(id) = edition
                        && active.is_some()
                    {
                        ensure!(
                            browser
                                .catalog
                                .paths
                                .iter()
                                .any(|p| edition::title(p) == id),
                            "Bible not installed"
                        );
                    }
                    self.load_api_edition(
                        edition.map(str::to_owned),
                        reference.to_owned(),
                        play,
                        w,
                        cx,
                    );
                    return Ok(());
                }
                Passage::start(browser, &library.shelf, reference, play)?
            }
            Command::Move { back } => {
                let active = active.context("Choose a local edition")?;
                let reading = library.shelf.reading(browser, &browser.selected)?;
                let playing = self.screen.scripture
                    && !self.screen.hide_text
                    && library.transport.live.as_ref().is_some_and(|s| {
                        s.as_ptr() == Arc::as_ptr(&self.project().shows[self.selection.show])
                    })
                    && library.transport.cached(&reading, self.project())
                        == Some(self.selection.show)
                    && self.screen.position.as_ref().is_some_and(|(key, i)| {
                        key == &self.show().key && *i == self.selection.cue
                    });
                if playing {
                    writable(self.project())?;
                    // Advance split verses before moving outside this passage.
                    let index = self
                        .selection
                        .cue
                        .checked_add_signed(if back { -1 } else { 1 });
                    if let Some(i) = index.filter(|i| *i < self.show().cues.len()) {
                        self.take(i, cx);
                        return Ok(());
                    }
                }
                let selected = adjacent(&browser.selected, active.verses.len(), back)?;
                Passage::prepare(browser, &library.shelf, selected, playing, back)?
            }
        };
        self.apply_api_passage(passage, w, cx)
    }

    fn apply_api_passage(
        &mut self,
        passage: Passage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.scripture_available(cx)?;
        let cached = self
            .scripture
            .transport
            .cached(&passage.reading, self.project());
        if passage.show.is_some() {
            writable(self.project())?;
            ensure!(
                cached.is_some() || self.project().shows.len() < 4096,
                "Project is full"
            );
        }
        passage
            .reading
            .restore(&mut self.scripture.browser, &self.scripture.shelf)?;
        self.scripture.tab = Tab::Browse;
        self.reset_reference(w, cx);
        // Do not dismiss a form or another tool just to show a preview.
        if matches!(self.page, "API" | "Show") && matches!(self.drawer, "" | "Shows" | "Scripture")
        {
            self.page = "Show";
            self.drawer = "Scripture";
        }
        let Some(show) = passage.show.as_ref() else {
            self.scripture.transport.live = None;
            self.status = format!("Selected {}", passage.reading.title());
            return Ok(());
        };
        let cue = passage.cue(show);
        if let Some(i) = cached {
            self.selection.show = i;
            self.selection.cue = cue;
            self.scripture.transport.live = Some(Arc::downgrade(&self.selection.project.shows[i]));
            self.reset_editor(w, cx);
            self.take(cue, cx);
            self.status = format!("Presenting {}", passage.reading.title());
        } else if let Some(show) = passage.show {
            self.add_passage(show, passage.reading, Some(cue), w, cx);
        }
        Ok(())
    }
}
