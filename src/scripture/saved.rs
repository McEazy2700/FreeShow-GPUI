//! Local reference-only history. A saved reading carries the exact verse
//! references from both editions, never a file path, verse body or row index.
use super::{Browser, LIMIT, edition};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

const RECENT: usize = 100;
const FAVORITES: usize = 256;
const SIZE_MIB: u64 = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Reading {
    pub edition: String,
    pub references: Vec<String>,
    pub other: Option<String>,
    pub parallel: Vec<String>,
}

impl Reading {
    pub fn title(&self) -> String {
        super::parallel::title(&self.references)
    }

    pub fn restore(&self, browser: &mut Browser, shelf: &Shelf) -> Result<()> {
        let primary = browser
            .catalog
            .active
            .as_ref()
            .context("Edition unavailable")?;
        ensure!(
            self.edition == primary.name
                && self.other.as_deref() == browser.secondary.as_ref().map(|s| s.name.as_str()),
            "Choose the saved Bible versions first"
        );
        let selected = self
            .references
            .iter()
            .map(|r| {
                primary
                    .locate(r, None)
                    .with_context(|| format!("{r} is missing or ambiguous"))
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let first = *selected.first().context("Empty reading")?;
        let (book, chapter) = primary
            .books
            .iter()
            .enumerate()
            .find_map(|(i, b)| {
                b.chapters
                    .iter()
                    .position(|c| c.verses.contains(&first))
                    .map(|j| (i, j))
            })
            .context("Missing saved chapter")?;
        ensure!(
            *self == shelf.reading(browser, &selected)?,
            "Saved references have changed. Check the book links."
        );
        browser.open(book, chapter)?;
        browser.hits = Some(selected.iter().copied().collect());
        browser.selected = selected;
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Link {
    from: String,
    to: String,
    book: String,
    translated: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Shift {
    from: String,
    to: String,
    book: String,
    chapter: String,
    offset: i32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Shelf {
    pub favorites: Vec<Reading>,
    pub history: Vec<Reading>,
    pub comparison: Option<(String, String)>,
    links: Vec<Link>,
    offsets: Vec<Shift>,
    #[serde(skip)]
    pub unavailable: bool,
}

impl Shelf {
    pub fn unavailable() -> Self {
        Self {
            unavailable: true,
            ..Default::default()
        }
    }
    pub fn load(folder: &Path) -> Result<Self> {
        let path = folder.join("readings.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        ensure!(
            path.symlink_metadata()?.is_file(),
            "Invalid scripture history file"
        );
        let data = crate::text::read(&path, SIZE_MIB)?;
        let shelf: Self = serde_json::from_str(&data)?;
        ensure!(
            shelf.favorites.len() <= FAVORITES
                && shelf.history.len() <= RECENT
                && shelf.links.len() <= 1000
                && shelf.offsets.len() <= 2000
                && shelf
                    .offsets
                    .iter()
                    .all(|o| (-250..=250).contains(&o.offset)),
            "Oversized scripture history"
        );
        for entry in shelf.favorites.iter().chain(&shelf.history) {
            ensure!(
                (1..=LIMIT).contains(&entry.references.len())
                    && entry.parallel.len()
                        == if entry.other.is_some() {
                            entry.references.len()
                        } else {
                            0
                        }
                    && entry
                        .references
                        .iter()
                        .chain(&entry.parallel)
                        .all(|r| r.len() <= 336)
                    && entry.edition.len() <= 256
                    && entry
                        .other
                        .as_ref()
                        .is_none_or(|o| o.len() <= 256 && o != &entry.edition),
                "Invalid saved reading"
            );
        }
        Ok(shelf)
    }

    // Update memory only after successful atomic persistence.
    pub fn edit(
        &mut self,
        folder: &Path,
        edit: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            !self.unavailable,
            "Repair scripture/readings.json before saving"
        );
        let mut next = self.clone();
        edit(&mut next)?;
        let bytes = serde_json::to_vec(&next)?;
        ensure!(
            bytes.len() as u64 <= SIZE_MIB * 1024 * 1024,
            "Remove older readings to free space"
        );
        crate::save(&folder.join("readings.json"), &bytes)?;
        *self = next;
        Ok(())
    }

    pub fn record(&mut self, entry: Reading) {
        self.history.retain(|r| r != &entry);
        self.history.insert(0, entry);
        self.history.truncate(RECENT);
    }

    pub fn toggle(&mut self, entry: Reading) -> Result<bool> {
        if let Some(i) = self.favorites.iter().position(|r| r == &entry) {
            self.favorites.remove(i);
            return Ok(false);
        }
        ensure!(
            self.favorites.len() < FAVORITES,
            "Remove older favorites to save more"
        );
        self.favorites.insert(0, entry);
        Ok(true)
    }

    pub fn mapping(&self, from: &str, to: &str, book: &str) -> Option<&str> {
        self.links
            .iter()
            .find(|l| l.from == from && l.to == to && l.book == book)
            .map(|l| l.translated.as_str())
    }

    pub fn link(
        &mut self,
        from: &str,
        to: &str,
        book: &str,
        translated: Option<&str>,
    ) -> Result<()> {
        if self.mapping(from, to, book) != translated {
            self.offsets
                .retain(|o| !(o.from == from && o.to == to && o.book == book));
        }
        self.links
            .retain(|l| !(l.from == from && l.to == to && l.book == book));
        if let Some(translated) = translated {
            ensure!(self.links.len() < 1000, "Too many book links");
            self.links.push(Link {
                from: from.into(),
                to: to.into(),
                book: book.into(),
                translated: translated.into(),
            });
        }
        Ok(())
    }

    pub fn offset(&self, from: &str, to: &str, book: &str, chapter: &str) -> i32 {
        self.offsets
            .iter()
            .find(|o| o.from == from && o.to == to && o.book == book && o.chapter == chapter)
            .map_or(0, |o| o.offset)
    }
    pub fn shift(
        &mut self,
        from: &str,
        to: &str,
        book: &str,
        chapter: &str,
        delta: i32,
    ) -> Result<i32> {
        let offset = if delta == 0 {
            0
        } else {
            self.offset(from, to, book, chapter).saturating_add(delta)
        };
        ensure!(
            (-250..=250).contains(&offset),
            "Verse offset must be within 250"
        );
        self.offsets
            .retain(|o| !(o.from == from && o.to == to && o.book == book && o.chapter == chapter));
        if offset != 0 {
            ensure!(self.offsets.len() < 2000, "Too many chapter offsets");
            self.offsets.push(Shift {
                from: from.into(),
                to: to.into(),
                book: book.into(),
                chapter: chapter.into(),
                offset,
            });
        }
        Ok(offset)
    }
    pub fn secondary<'a>(
        &self,
        primary: &str,
        secondary: &'a edition::Edition,
        reference: &str,
    ) -> Option<&'a (String, String)> {
        let (left, verse) = reference.rsplit_once(':')?;
        let (book, chapter) = left.rsplit_once(' ')?;
        let mapping = self.mapping(primary, &secondary.name, book);
        let offset = self.offset(primary, &secondary.name, book, chapter);
        let position = if offset == 0 {
            secondary.locate(reference, mapping)?
        } else {
            let number = verse.parse::<u32>().ok()?;
            // A shift only applies to plain positive numbers. Never carry a
            // missing or split verse into an adjacent chapter.
            if number == 0 || number.to_string() != verse {
                return None;
            }
            let shifted = number.checked_add_signed(offset)?;
            if shifted == 0 {
                return None;
            }
            secondary.locate(&format!("{left}:{shifted}"), mapping)?
        };
        secondary.verses.get(position)
    }
    /// The tray repaints during playback. Avoid cloning the selected verses
    /// on each frame and only resolve the second column for a possible hit.
    pub fn is_favorite(&self, browser: &Browser) -> bool {
        let Some(primary) = browser.catalog.active.as_ref() else {
            return false;
        };
        let secondary = browser.secondary.as_ref();
        !browser.selected.is_empty()
            && self.favorites.iter().any(|r| {
                r.edition == primary.name
                    && secondary.map(|e| e.name.as_str()) == r.other.as_deref()
                    && browser.selected.len() == r.references.len()
                    && browser
                        .selected
                        .iter()
                        .zip(&r.references)
                        .all(|(&i, reference)| {
                            primary
                                .verses
                                .get(i)
                                .is_some_and(|(src, _)| src == reference)
                        })
                    && secondary.is_none_or(|b| {
                        r.references
                            .iter()
                            .zip(&r.parallel)
                            .all(|(reference, other)| {
                                self.secondary(&primary.name, b, reference)
                                    .is_some_and(|(src, _)| src == other)
                            })
                    })
            })
    }

    pub fn reading(&self, browser: &Browser, selected: &BTreeSet<usize>) -> Result<Reading> {
        let primary = browser
            .catalog
            .active
            .as_ref()
            .context("Import a Bible first")?;
        ensure!(
            (1..=LIMIT).contains(&selected.len()),
            "Select 1 to {LIMIT} verses"
        );
        let mut result = Reading {
            edition: primary.name.clone(),
            other: browser.secondary.as_ref().map(|b| b.name.clone()),
            ..Default::default()
        };
        for &i in selected {
            let (reference, _) = primary.verses.get(i).context("Verse unavailable")?;
            ensure!(
                primary.locate(reference, None) == Some(i),
                "No unique match for {reference} in {}",
                primary.name
            );
            if let Some(secondary) = &browser.secondary {
                let (parallel,_) = self.secondary(&primary.name,secondary,reference)
                    .with_context(||format!(
                        "No unique match for {reference} in {}. Link books or turn off comparison.",
                        secondary.name
                    ))?;
                result.parallel.push(parallel.clone());
            }
            result.references.push(reference.clone());
        }
        Ok(result)
    }
}
