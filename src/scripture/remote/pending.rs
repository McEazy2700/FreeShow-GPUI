//! A cold edition can contain hundreds of thousands of verses. Keep disk I/O
//! and indexing off the operator thread and never take a late result.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn load(
    folder: &Path,
    id: Option<&str>,
    reference: &str,
    play: bool,
) -> Result<(Browser, Shelf, Passage)> {
    ensure!(
        folder.symlink_metadata()?.is_dir(),
        "Use a local scripture directory"
    );
    let paths = edition::paths(folder)?;
    ensure!(!paths.is_empty(), "Import a Bible first");
    let preference = folder.join("selected.txt");
    if let Ok(info) = preference.symlink_metadata() {
        ensure!(info.is_file(), "Invalid scripture preferences");
    }
    let name = match id {
        Some(name) => name.to_owned(),
        None if preference.try_exists()? => crate::text::read(&preference, 1)?,
        None if paths.len() == 1 => edition::title(&paths[0]).to_owned(),
        None => bail!("Select a Bible in Scripture first"),
    };
    // The requested ID is compared to installed names. It is never a path.
    let edition = session::named(&paths, &name)?;
    let shelf = Shelf::load(folder)?;
    let secondary = shelf
        .comparison
        .as_ref()
        .filter(|(primary, _)| primary == &name)
        .map(|(_, other)| session::named(&paths, other))
        .transpose()?;
    let browser = Browser {
        catalog: Catalog {
            paths,
            active: Some(edition),
        },
        secondary,
        ..Default::default()
    };
    let passage = Passage::start(&browser, &shelf, reference, play)?;
    Ok((browser, shelf, passage))
}

pub(super) struct Guard {
    started: Instant,
    session: u64,
    location: (&'static str, &'static str, usize, usize),
    tab: Tab,
    revision: usize,
    shows: Vec<Weak<Show>>,
    project: Option<Weak<V>>,
    name: String,
    live: Option<Weak<crate::Cue>>,
    source: Option<Weak<crate::dynamic::Source>>,
    hidden: (bool, bool),
}
fn same<T>(old: &Option<Weak<T>>, new: &Option<Arc<T>>) -> bool {
    old.as_ref().map(Weak::as_ptr) == new.as_ref().map(Arc::as_ptr)
}
impl Guard {
    pub(super) fn capture(d: &Desk) -> Self {
        Self {
            started: Instant::now(),
            session: d.api_generation(),
            location: (d.page, d.drawer, d.selection.show, d.selection.cue),
            tab: d.scripture.tab,
            revision: d.scripture.browser.revision,
            shows: d.project().shows.iter().map(Arc::downgrade).collect(),
            project: d.project().interchange_data.as_ref().map(Arc::downgrade),
            name: d.project().name.clone(),
            live: d.screen.current.as_ref().map(Arc::downgrade),
            source: d.screen.dynamic.as_ref().map(Arc::downgrade),
            hidden: (d.screen.hide_text, d.screen.hide_bg),
        }
    }
    pub(super) fn valid(&self, d: &Desk) -> bool {
        !d.locked
            && d.page != "Edit"
            && self.started.elapsed() < Duration::from_secs(3)
            && self.session == d.api_generation()
            && self.location == (d.page, d.drawer, d.selection.show, d.selection.cue)
            && self.tab == d.scripture.tab
            && self.revision == d.scripture.browser.revision
            && self.name == d.project().name
            && self.shows.len() == d.project().shows.len()
            && self
                .shows
                .iter()
                .zip(&d.project().shows)
                .all(|(old, new)| old.as_ptr() == Arc::as_ptr(new))
            && same(&self.project, &d.project().interchange_data)
            && same(&self.live, &d.screen.current)
            && same(&self.source, &d.screen.dynamic)
            && self.hidden == (d.screen.hide_text, d.screen.hide_bg)
    }
}

impl Desk {
    pub(super) fn load_api_edition(
        &mut self,
        id: Option<String>,
        reference: String,
        play: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = home().join("scripture");
        let guard = Guard::capture(self);
        self.scripture.generation += 1;
        let generation = self.scripture.generation;
        self.scripture.loading = true;
        let task = cx
            .background_executor()
            .spawn(async move { load(&folder, id.as_deref(), &reference, play) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |d, w, cx| {
                if d.scripture.generation != generation {
                    return;
                }
                d.scripture.loading = false;
                if !guard.valid(d) {
                    cx.notify();
                    return;
                }
                let apply = || -> Result<()> {
                    d.scripture_available(cx)?;
                    let (browser, shelf, passage) = result?;
                    if play {
                        writable(d.project())?;
                        ensure!(d.project().shows.len() < 4096, "Project is full");
                    }
                    save(
                        &home().join("scripture/selected.txt"),
                        passage.reading.edition.as_bytes(),
                    )?;
                    d.scripture.browser = browser;
                    d.scripture.shelf = shelf;
                    d.scripture.transport = Transport::default();
                    d.apply_api_passage(passage, w, cx)
                };
                if let Err(e) = apply() {
                    d.status = format!("Scripture • {e}");
                }
                d.sync(cx);
            });
        })
        .detach();
    }
}
