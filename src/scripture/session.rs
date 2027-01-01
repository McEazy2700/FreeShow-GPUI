use super::*;
use saved::{Reading, Shelf};

struct Session {
    browser: Browser,
    shelf: Shelf,
    warning: Option<String>,
}
pub(crate) struct Imported(Box<Session>);

pub(super) fn named(paths: &[PathBuf], name: &str) -> Result<edition::Edition> {
    let path = paths
        .iter()
        .find(|p| edition::title(p) == name)
        .with_context(|| format!("Bible not installed: {name}"))?;
    edition::read(path)
}

impl Imported {
    pub(super) fn new(folder: &Path, catalog: Catalog) -> Self {
        let mut warning = None;
        let shelf = Shelf::load(folder).unwrap_or_else(|e| {
            warning = Some(format!("Scripture history unavailable • {e}"));
            Shelf::unavailable()
        });
        let mut browser = Browser {
            catalog,
            ..Default::default()
        };
        if let Some(primary) = &browser.catalog.active
            && let Some((a, b)) = &shelf.comparison
            && a == &primary.name
            && a != b
        {
            match named(&browser.catalog.paths, b) {
                Ok(secondary) => browser.secondary = Some(secondary),
                Err(e) => warning = Some(format!("Comparison unavailable • {e}")),
            }
        }
        Self(Box::new(Session {
            browser,
            shelf,
            warning,
        }))
    }

    pub(super) fn recall(folder: &Path, entry: Reading) -> Result<Self> {
        let paths = edition::paths(folder)?;
        let active = Some(named(&paths, &entry.edition)?);
        let secondary = entry
            .other
            .as_deref()
            .map(|other| named(&paths, other))
            .transpose()?;
        let mut browser = Browser {
            catalog: Catalog { paths, active },
            secondary,
            ..Default::default()
        };
        let shelf = Shelf::load(folder)?;
        entry.restore(&mut browser, &shelf)?;
        Ok(Self(Box::new(Session {
            browser,
            shelf,
            warning: None,
        })))
    }
}

impl Desk {
    pub(super) fn load_scripture(
        &mut self,
        path: Option<PathBuf>,
        recall: Option<Reading>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scripture.loading = true;
        self.scripture.generation += 1;
        let request = self.scripture.generation;
        let task = cx.background_executor().spawn(async move {
            let folder = home().join("scripture");
            if let Some(entry) = recall {
                Imported::recall(&folder, entry)
            } else {
                Ok(Imported::new(
                    &folder,
                    Catalog::open(&folder, path.as_deref())?,
                ))
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |desk, w, cx| {
                if desk.scripture.generation != request {
                    return;
                }
                desk.scripture.loading = false;
                let requested = desk.scripture.pending_caption.take() == Some(request);
                match result {
                    Ok(imported) => desk.install_scripture(imported, w, cx),
                    Err(e) => desk.status = format!("Scripture • {e}"),
                }
                if requested && desk.drawer == "Scripture" {
                    desk.finish_caption_lookup(
                        desk.scripture.browser.catalog.active.is_some(),
                        w,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn install_scripture(
        &mut self,
        imported: Imported,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session {
            browser,
            shelf,
            warning,
        } = *imported.0;
        self.scripture.loading = false;
        self.scripture.generation += 1;
        self.scripture.transport = Default::default();
        self.scripture.pending_caption = None;
        self.scripture.browser = browser;
        self.scripture.shelf = shelf;
        self.scripture.tab = Tab::Browse;
        self.reset_reference(w, cx);
        if let Some(message) = warning {
            self.status = message;
        } else if let Some(book) = &self.scripture.browser.catalog.active {
            self.status = format!("{} • {} verses", book.name, book.verses.len());
        }
    }

    pub(super) fn compare(
        &mut self,
        i: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let b = &self.scripture.browser;
        let name = b
            .catalog
            .active
            .as_ref()
            .context("Select a Bible first")?
            .name
            .clone();
        let path = b.catalog.paths.get(i).context("Unknown edition")?.clone();
        let title = edition::title(&path);
        ensure!(name != title, "Choose another version to compare");
        if b.secondary.as_ref().is_some_and(|e| e.name == title) {
            self.scripture.browser.secondary = None;
            self.scripture.tab = Tab::Browse;
            self.status = match self.scripture.shelf.edit(&home().join("scripture"), |s| {
                s.comparison = None;
                Ok(())
            }) {
                Ok(()) => "Comparison off".into(),
                Err(e) => format!("Comparison off, setting not saved • {e}"),
            };
            return Ok(());
        }
        self.scripture.loading = true;
        self.scripture.generation += 1;
        let request = self.scripture.generation;
        let task = cx
            .background_executor()
            .spawn(async move { edition::read(&path) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |desk, _, cx| {
                if desk.scripture.generation != request {
                    return;
                }
                let library = &mut desk.scripture;
                library.loading = false;
                match result {
                    Ok(secondary) => {
                        let pair = (name, secondary.name.clone());
                        desk.status = format!("Comparing {} + {}", pair.0, pair.1);
                        if let Err(e) = library.shelf.edit(&home().join("scripture"), |s| {
                            s.comparison = Some(pair);
                            Ok(())
                        }) {
                            desk.status = format!("Comparison active but not saved • {e}");
                        }
                        library.browser.secondary = Some(secondary);
                        library.tab = Tab::Browse;
                    }
                    Err(e) => desk.status = format!("Comparison unavailable • {e}"),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
