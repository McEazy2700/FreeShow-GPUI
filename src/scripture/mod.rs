//! The scripture drawer never takes a verse live implicitly. Selecting,
//! searching and changing editions are separate from Add and Add & present.
use super::*;
use anyhow::Context as _;
use edition::{Catalog, LIMIT};
use gpui_component::input::InputEvent;
use std::{collections::BTreeSet, path::Path};
mod edition;
mod parallel;
mod remote;
mod saved;
mod session;
mod spoken;
mod tray;
pub(crate) use session::Imported;
#[cfg(test)]
mod comparison_tests;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Browse,
    Link,
    Favorites,
    History,
}

const PAGE: usize = 50;
#[derive(Clone, Debug)]
pub(super) enum Action {
    Version(usize),
    Compare(usize),
    Tab(Tab),
    Link(Option<usize>),
    Offset(i32),
    Favorite,
    Recall(usize),
    Remove(usize),
    ClearHistory,
    Book(usize),
    Chapter(usize),
    Toggle(usize),
    All,
    Clear,
    Page(i32),
    Find,
    Review {
        generation: u64,
        revision: usize,
        index: usize,
    },
    Add {
        present: bool,
    },
}

#[derive(Default)]
struct Browser {
    catalog: Catalog,
    secondary: Option<edition::Edition>,
    book: usize,
    chapter: usize,
    hits: Option<Vec<usize>>,
    suggestions: Vec<spoken::Suggestion>,
    from_caption: bool,
    pending_query: bool,
    selected: BTreeSet<usize>,
    page: usize,
    revision: usize,
}

impl Browser {
    fn open(&mut self, book: usize, chapter: usize) -> Result<()> {
        ensure!(
            self.catalog
                .active
                .as_ref()
                .and_then(|e| e.books.get(book))
                .and_then(|b| b.chapters.get(chapter))
                .is_some(),
            "Unknown chapter"
        );
        self.book = book;
        self.chapter = chapter;
        self.hits = None;
        self.suggestions.clear();
        self.from_caption = false;
        self.pending_query = false;
        self.selected.clear();
        self.page = 0;
        self.revision += 1;
        Ok(())
    }
    // A changed query must invalidate the old selection immediately,
    // before the operator can press Add & present.
    fn changed_query(&mut self, raw: &str) {
        self.suggestions.clear();
        self.from_caption = false;
        self.pending_query = !raw.trim().is_empty();
        self.hits = self.pending_query.then(Vec::new);
        self.selected.clear();
        self.page = 0;
        self.revision += 1;
    }
    fn search(&mut self, raw: &str) -> Result<()> {
        self.changed_query(raw);
        self.pending_query = false;
        if raw.trim().is_empty() {
            self.hits = None;
            return Ok(());
        }
        let edition = self
            .catalog
            .active
            .as_ref()
            .context("Import a Bible first")?;
        let literal = edition.find(raw);
        // Keep successful literal and numeric references unchanged. Only
        // offer an interpretation when the literal lookup did not resolve.
        if raw.len() <= 512
            && !raw.trim_end().ends_with([',', ';'])
            && !matches!(&literal, Ok((rows, _)) if !rows.is_empty())
        {
            self.suggestions = spoken::find(edition, raw);
            if !self.suggestions.is_empty() {
                return Ok(());
            }
        }
        let (hits, exact) = literal?;
        if let Some(&first) = hits.first() {
            if let Some((book, chapter)) = edition.books.iter().enumerate().find_map(|(b, book)| {
                book.chapters
                    .iter()
                    .position(|ch| ch.verses.contains(&first))
                    .map(|c| (b, c))
            }) {
                self.book = book;
                self.chapter = chapter;
            }
            if exact && hits.len() <= LIMIT {
                self.selected.extend(hits.iter().copied());
            }
        }
        self.hits = Some(hits);
        Ok(())
    }
    fn caption(&mut self, draft: &str) -> Result<()> {
        self.changed_query(draft);
        self.pending_query = false;
        self.from_caption = true;
        self.hits = Some(vec![]);
        let edition = self
            .catalog
            .active
            .as_ref()
            .context("Import a Bible first")?;
        self.suggestions = spoken::find(edition, draft);
        Ok(())
    }
    fn review(&mut self, revision: usize, index: usize) -> Result<String> {
        ensure!(
            revision == self.revision,
            "Reference suggestions have changed"
        );
        let candidate = self
            .suggestions
            .get(index)
            .context("Choose a current reference")?;
        let title = candidate.title.clone();
        let rows = &candidate.rows;
        let edition = self
            .catalog
            .active
            .as_ref()
            .context("Import a Bible first")?;
        ensure!(
            edition
                .passage_indices(&title)?
                .into_iter()
                .eq(rows.iter().copied()),
            "The edition changed. Search again."
        );
        self.search(&title)?;
        Ok(title)
    }
    fn rows(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        let range = self.catalog.active.as_ref().map_or(0..0, |e| {
            e.books[self.book].chapters[self.chapter].verses.clone()
        });
        (0..self.hits.as_ref().map_or(range.len(), Vec::len))
            .map(move |i| self.hits.as_ref().map_or(range.start + i, |hits| hits[i]))
    }
    fn turn(&mut self, delta: i32) {
        let last = self.rows().len().saturating_sub(1) / PAGE;
        self.page = self.page.saturating_add_signed(delta as isize).min(last);
        self.revision += 1;
    }
    fn select_all(&mut self) -> Result<()> {
        ensure!(
            self.rows().len() <= LIMIT,
            "Select at most {LIMIT} verses. Use a narrower reference."
        );
        self.selected = self.rows().collect();
        Ok(())
    }
    fn toggle(&mut self, i: usize) -> Result<()> {
        ensure!(
            self.rows()
                .skip(self.page * PAGE)
                .take(PAGE)
                .any(|j| j == i),
            "Verse is no longer visible"
        );
        if !self.selected.remove(&i) {
            ensure!(self.selected.len() < LIMIT, "Select at most {LIMIT} verses");
            self.selected.insert(i);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Library {
    browser: Browser,
    transport: remote::Transport,
    shelf: saved::Shelf,
    tab: Tab,
    loading: bool,
    generation: u64,
    pending_caption: Option<u64>,
    query: Option<Field>,
    input: Option<Subscription>,
}
pub(crate) fn import(path: &Path, verses: edition::Verses) -> Result<Imported> {
    let folder = home().join("scripture");
    Ok(Imported::new(
        &folder,
        Catalog::import(&folder, path, verses)?,
    ))
}

impl Desk {
    fn reset_reference(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.set_reference("", w, cx)
    }
    fn set_reference(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        let query = field(text, "John 3:16 or spoken words", 1, w, cx);
        self.scripture.input = Some(cx.subscribe(&query, |desk, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                desk.scripture.tab = Tab::Browse;
                desk.scripture.browser.changed_query(&value(&field, cx));
                cx.notify();
            } else if let InputEvent::PressEnter { .. } = event {
                desk.status = desk
                    .scripture
                    .browser
                    .search(&value(&field, cx))
                    .err()
                    .map_or_else(String::new, |e| e.to_string());
                cx.notify();
            }
        }));
        self.scripture.query = Some(query);
    }
    pub(super) fn open_scripture(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.scripture.query.is_none() {
            self.reset_reference(w, cx);
        }
        if self.scripture.browser.catalog.active.is_none() && !self.scripture.loading {
            self.load_scripture(None, None, w, cx);
        }
    }
    pub(crate) fn invalidate_caption_lookup(&mut self) {
        self.scripture.pending_caption = None;
        if self.scripture.browser.from_caption {
            self.scripture.browser.changed_query("");
        }
    }
    pub(crate) fn lookup_caption(
        &mut self,
        draft: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<&'static str> {
        ensure!(
            self.page == "Captions" && !self.locked,
            "Open Captions and unlock first"
        );
        ensure!(
            !self.scripture.loading,
            "Wait for the local edition and try again"
        );
        self.drawer = "Scripture";
        self.scripture.tab = Tab::Browse;
        if self.scripture.browser.catalog.active.is_none() {
            self.open_scripture(w, cx);
            self.scripture.pending_caption = Some(self.scripture.generation);
            return Ok("Opening local scripture for private review…");
        }
        self.reset_reference(w, cx);
        let b = &mut self.scripture.browser;
        b.caption(draft)?;
        Ok(if b.suggestions.is_empty() {
            "No reference identified in this edition."
        } else {
            "Review a suggestion in Scripture. Nothing has been sent."
        })
    }
    pub(super) fn scripture_command(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.scripture.loading, "Loading scripture");
        let browser = &mut self.scripture.browser;
        let shelf = &mut self.scripture.shelf;
        let folder = home().join("scripture");
        if matches!(action, Action::Find | Action::Book(_) | Action::Chapter(_)) {
            self.scripture.tab = Tab::Browse;
        }
        match action {
            Action::Compare(i) => self.compare(i, w, cx)?,
            Action::Tab(tab) => self.scripture.tab = tab,
            Action::Offset(delta) => {
                let primary = browser.catalog.active.as_ref().context("Select a Bible")?;
                let secondary = browser
                    .secondary
                    .as_ref()
                    .context("Choose another edition")?;
                let book = &primary.books[browser.book];
                let chapter = &book.chapters[browser.chapter].label;
                shelf.edit(&folder, |s| {
                    let shift =
                        s.shift(&primary.name, &secondary.name, &book.name, chapter, delta)?;
                    self.status = format!(
                        "{} {chapter} • {} verse offset {shift:+}",
                        book.name, secondary.name
                    );
                    Ok(())
                })?;
            }
            Action::Link(index) => {
                let primary = browser.catalog.active.as_ref().context("Select a Bible")?;
                let secondary = browser
                    .secondary
                    .as_ref()
                    .context("Choose another edition for comparison")?;
                let book = &primary.books[browser.book].name;
                let target = index
                    .map(|i| {
                        secondary
                            .books
                            .get(i)
                            .map(|b| b.name.as_str())
                            .context("Unknown book")
                    })
                    .transpose()?;
                shelf.edit(&folder, |s| {
                    s.link(&primary.name, &secondary.name, book, target)
                })?;
                self.scripture.tab = Tab::Browse;
                self.status = format!("{} • {}", book, target.unwrap_or("Match by name"));
            }
            Action::Favorite => {
                let entry = shelf.reading(browser, &browser.selected)?;
                shelf.edit(&folder, |s| {
                    self.status = if s.toggle(entry)? {
                        "Saved favorite"
                    } else {
                        "Removed favorite"
                    }
                    .into();
                    Ok(())
                })?;
            }
            Action::Recall(i) => {
                let list = match self.scripture.tab {
                    Tab::History => &shelf.history,
                    Tab::Favorites => &shelf.favorites,
                    _ => anyhow::bail!("Open favorites or history first"),
                };
                let entry = list.get(i).context("Saved reading unavailable")?.clone();
                browser.selected.clear();
                if browser
                    .catalog
                    .active
                    .as_ref()
                    .is_some_and(|a| a.name == entry.edition)
                    && browser.secondary.as_ref().map(|b| b.name.as_str()) == entry.other.as_deref()
                {
                    entry.restore(browser, shelf)?;
                    self.reset_reference(w, cx);
                    self.scripture.tab = Tab::Browse;
                    self.status = format!("Selected {}", entry.title());
                } else {
                    self.load_scripture(None, Some(entry), w, cx);
                }
            }
            Action::Remove(i) => {
                let tab = self.scripture.tab;
                shelf.edit(&folder, |s| {
                    let list = match tab {
                        Tab::Favorites => &mut s.favorites,
                        Tab::History => &mut s.history,
                        _ => anyhow::bail!("Open favorites or history first"),
                    };
                    ensure!(i < list.len(), "Saved reading unavailable");
                    list.remove(i);
                    Ok(())
                })?;
            }
            Action::ClearHistory => shelf.edit(&folder, |s| {
                s.history.clear();
                Ok(())
            })?,
            Action::Version(i) => {
                let path = browser
                    .catalog
                    .paths
                    .get(i)
                    .context("Unknown edition")?
                    .clone();
                self.load_scripture(Some(path), None, w, cx);
            }
            Action::Book(i) => {
                browser.open(i, 0)?;
                self.reset_reference(w, cx);
            }
            Action::Chapter(i) => {
                browser.open(browser.book, i)?;
                self.reset_reference(w, cx);
            }
            Action::Find => browser.search(&value(
                self.scripture.query.as_ref().context("Enter a reference")?,
                cx,
            ))?,
            Action::Review {
                generation,
                revision,
                index,
            } => {
                ensure!(
                    generation == self.scripture.generation
                        && self.drawer == "Scripture"
                        && self.scripture.tab == Tab::Browse,
                    "Reference suggestions have changed"
                );
                let title = browser.review(revision, index)?;
                self.set_reference(&title, w, cx);
                self.status = format!("Review {title} before adding");
            }
            Action::Toggle(i) => browser.toggle(i)?,
            Action::All => browser.select_all()?,
            Action::Clear => {
                browser.selected.clear();
                browser.suggestions.clear();
                browser.from_caption = false;
                browser.revision += 1;
            }
            Action::Page(delta) => browser.turn(delta),
            Action::Add { present } => {
                ensure!(!present || !self.locked, "Unlock output first");
                let reading = shelf.reading(browser, &browser.selected)?;
                let show = browser.show(&reading)?;
                if self.page == "Edit" && self.editor.changed(self.show(), cx) {
                    self.execute(Apply, w, cx)?;
                }
                self.add_passage(show, reading, present.then_some(0), w, cx);
            }
        }
        Ok(())
    }
    fn add_passage(
        &mut self,
        show: Show,
        reading: saved::Reading,
        play: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = home().join("scripture");
        self.checkpoint();
        self.selection.show = self.selection.project.shows.len();
        self.selection.cue = 0;
        self.status = format!("Added {}", show.name());
        self.selection.project.shows.push(Arc::new(show));
        self.page = "Show";
        self.changed(w, cx);
        if let Some(index) = play {
            self.scripture
                .transport
                .remember(&reading, &self.selection.project.shows[self.selection.show]);
            self.take(index, cx);
        }
        if let Err(e) = self.scripture.shelf.edit(&folder, |s| {
            s.record(reading);
            Ok(())
        }) {
            self.status = format!("Added passage • History unavailable • {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Browser, Catalog, Path, Show, edition};
    fn fixture() -> edition::Verses {
        [
            ("Genesis 1:1", "Opening words."),
            ("John 3:1", "ONE phrase here."),
            ("John 3:2", "Two."),
            ("John 3:10", "Ten."),
            ("John 4:1", "Another phrase here."),
            ("1 John 1:1", "現代語訳。"),
        ]
        .into_iter()
        .map(|(r, t)| (r.into(), t.into()))
        .collect()
    }
    fn browser() -> Browser {
        let dir = tempfile::tempdir().unwrap();
        Browser {
            catalog: Catalog::import(dir.path(), Path::new("Study.xml"), fixture()).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn precise_references_ranges_and_unicode_search() {
        let mut b = browser();
        for (q, expected) in [
            ("John 3:1", vec![1]),
            ("Joh. 3:1", vec![1]),
            ("1 Joh. 1:1", vec![5]),
            ("John 3:10", vec![3]),
            ("john3:1–2,10", vec![1, 2, 3]),
            ("John 3:2-4:1", vec![2, 3, 4]),
            ("John 3:1,2;4:1", vec![1, 2, 4]),
            ("John 3", vec![1, 2, 3]),
            ("1 John 1:1", vec![5]),
        ] {
            b.search(q).unwrap();
            assert_eq!(b.rows().collect::<Vec<_>>(), expected, "{q}");
            assert_eq!(
                b.selected.iter().copied().collect::<Vec<_>>(),
                expected,
                "{q}"
            );
        }
        b.search("PHRASE here").unwrap();
        assert_eq!(b.rows().collect::<Vec<_>>(), vec![1, 4]);
        assert!(b.selected.is_empty());
        b.search("語訳").unwrap();
        assert_eq!(b.rows().collect::<Vec<_>>(), vec![5]);
        b.search("John").unwrap();
        assert_eq!(b.rows().collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        assert!(b.selected.is_empty());
    }
    #[test]
    fn failed_search_never_leaves_an_old_passage_selected() {
        let mut b = browser();
        for q in [
            "John 3:12",
            "John 3:10-2",
            "John 4:1-3:1",
            "John 9",
            "John 3:1,404",
        ] {
            b.search("John 3:1").unwrap();
            assert_eq!(b.selected.len(), 1);
            assert!(b.search(q).is_err(), "{q}");
            assert!(b.selected.is_empty());
            assert_eq!(b.rows().len(), 0);
            assert!(
                b.catalog
                    .active
                    .as_ref()
                    .unwrap()
                    .passage(&b.selected)
                    .is_err()
            );
        }
        b.search("John 3:1").unwrap();
        b.changed_query("John 4");
        assert!(b.selected.is_empty());
        assert!(b.pending_query);
        assert_eq!(b.rows().len(), 0);
        b.search("missing words").unwrap();
        assert_eq!(b.rows().len(), 0);
        b.open(1, 1).unwrap();
        assert_eq!(b.rows().collect::<Vec<_>>(), vec![4]);
        assert!(b.toggle(0).is_err());
        b.toggle(4).unwrap();
        assert_eq!(b.selected.len(), 1);
        b.open(1, 0).unwrap();
        assert!(b.selected.is_empty());
    }
    #[test]
    fn unlimited_search_results_are_paged_and_multi_selection_is_bounded() {
        let rows: Vec<_> = (1..=325)
            .map(|i| (format!("Test 1:{i}"), format!("Line number {i}")))
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let mut b = Browser {
            catalog: Catalog::import(dir.path(), Path::new("Test.xml"), rows).unwrap(),
            ..Default::default()
        };
        b.search("Line number").unwrap();
        assert_eq!(b.rows().len(), 325);
        assert!(b.select_all().is_err());
        b.turn(500);
        assert_eq!(b.page, 6);
        b.toggle(324).unwrap();
        b.turn(-20);
        assert_eq!(b.page, 0);
        b.toggle(2).unwrap();
        let s = b
            .catalog
            .active
            .as_ref()
            .unwrap()
            .passage(&b.selected)
            .unwrap();
        assert_eq!(s.cues[0].text, "Line number 3\nTest 1:3");
        assert_eq!(s.cues[1].text, "Line number 325\nTest 1:325");
        assert_eq!(s.data["meta"]["version"], "Test");
    }
    #[test]
    fn persist_switch_reload_and_keep_prior_editions() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("scripture");
        assert!(Catalog::open(&base, None).unwrap().active.is_none());
        let path = Path::new("../../Study.xml");
        let first = Catalog::import(&base, path, fixture()).unwrap();
        assert!(first.paths[0].parent() == Some(base.as_path()));
        assert_eq!(first.active.as_ref().unwrap().name, "Study");
        assert_eq!(
            Catalog::import(&base, path, fixture()).unwrap().paths.len(),
            1
        );
        let mut changed = fixture();
        changed[0].1 = "Another reading".into();
        let second = Catalog::import(&base, path, changed.clone()).unwrap();
        assert_eq!(second.paths.len(), 2);
        assert_eq!(
            Catalog::open(&base, None).unwrap().active.unwrap().verses,
            changed
        );
        Catalog::open(&base, Some(&first.paths[0])).unwrap();
        assert_eq!(
            Catalog::open(&base, None).unwrap().active.unwrap().verses,
            fixture()
        );
        assert!(Catalog::open(&base, Some(Path::new("../bogus.json"))).is_err());
        std::fs::write(&first.paths[0], b"invalid").unwrap();
        assert_eq!(
            Catalog::open(&base, None).unwrap().active.unwrap().verses,
            changed
        );
        assert!(Catalog::import(&base, path, vec![]).is_err());
        assert_eq!(Catalog::open(&base, None).unwrap().paths.len(), 2);
    }
    #[test]
    fn passage_splits_long_unicode_text_without_losing_characters() {
        let long = "🌲漢字".repeat(128);
        let dir = tempfile::tempdir().unwrap();
        let rows = vec![
            ("Book 7:1".to_owned(), long.clone()),
            ("Book 7:2".to_owned(), "A short phrase".into()),
        ];
        let mut b = Browser {
            catalog: Catalog::import(dir.path(), Path::new("Edition.xml"), rows).unwrap(),
            ..Default::default()
        };
        b.select_all().unwrap();
        let s = b
            .catalog
            .active
            .as_ref()
            .unwrap()
            .passage(&b.selected)
            .unwrap();
        assert_eq!(s.name(), "Book 7:1–2");
        assert_eq!(s.cues.len(), 4);
        let restored = s.cues[..3]
            .iter()
            .map(|c| c.text.strip_suffix("\nBook 7:1").unwrap())
            .collect::<String>();
        assert_eq!(restored, long);
        assert_eq!(s.cues[3].text, "A short phrase\nBook 7:2");
        assert_eq!(
            Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap())
                .unwrap()
                .data,
            s.data
        );
    }

    #[test]
    fn large_edition_reopens_and_searches_beyond_first_results() {
        let dir = tempfile::tempdir().unwrap();
        let mut rows = vec![];
        for book in 1..=66 {
            for chapter in 1..=20 {
                for verse in 1..=24 {
                    rows.push((
                        format!("Volume {book} {chapter}:{verse}"),
                        format!("Record from {book}, page {chapter}, row {verse}."),
                    ));
                }
            }
        }
        let count = rows.len();
        Catalog::import(dir.path(), Path::new("Large.xml"), rows).unwrap();
        let mut b = Browser {
            catalog: Catalog::open(dir.path(), None).unwrap(),
            ..Default::default()
        };
        b.search("Volume 66 20:24").unwrap();
        assert_eq!(b.rows().collect::<Vec<_>>(), vec![count - 1]);
        b.search("page 20, row 24.").unwrap();
        assert_eq!(b.rows().len(), 66);
        b.turn(1);
        b.toggle(count - 1).unwrap();
        assert_eq!(b.selected.len(), 1);
        assert!(b.search("Vol 2:1").is_err());
        assert!(b.selected.is_empty());
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn scripture_ready(&self) -> bool {
        assert!(!self.status.contains("skipped"), "{}", self.status);
        !self.scripture.loading && self.scripture.browser.catalog.active.is_some()
    }

    pub(super) fn exercise_scripture(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use self::Action::{Add, Book, Chapter, Find, Toggle};
        let command = |a| Cmd::Scripture(a);
        match step {
            0 => {
                assert_eq!(crate::operator::DATA.get(), Some(&home()));
                let fixture = home().join("Operator edition.xml");
                save(&fixture,br#"<bible><b n="Field"><c n="2"><v n="1">Intro.</v><v n="2">First reading.</v><v n="3">Second reading.</v></c></b></bible>"#).unwrap();
                if self.drawer != "Scripture" {
                    self.handle(Drawer("Scripture"), w, cx);
                }
                self.import(vec![fixture], "Scripture", w, cx);
            }
            1 => {
                assert_eq!(self.drawer, "Scripture");
                assert_eq!(self.scripture.browser.rows().len(), 3);
                // The primary came through the XML importer. Install a second
                // synthetic edition in the test home, with a translated book
                // name and one omitted verse to catch position-based matching.
                let folder = home().join("scripture");
                let primary = self.scripture.browser.catalog.paths[0].clone();
                let imported = Catalog::import(
                    &folder,
                    Path::new("Parallel.xml"),
                    vec![
                        ("Champ 2:2".into(), "Première lecture.".into()),
                        ("Champ 2:3".into(), "Deuxième lecture.".into()),
                    ],
                )
                .unwrap();
                let i = imported
                    .paths
                    .iter()
                    .position(|p| edition::title(p) == "Parallel")
                    .unwrap();
                self.scripture.browser.catalog = Catalog::open(&folder, Some(&primary)).unwrap();
                let position = self.screen.position.clone();
                let shows = self.project().shows.len();
                self.check_caption_lookup(w, cx);
                let b = &self.scripture.browser;
                assert!(b.from_caption && b.selected.is_empty());
                assert_eq!(b.suggestions.len(), 1);
                assert!(value(self.scripture.query.as_ref().unwrap(), cx).is_empty());
                let review = Action::Review {
                    generation: self.scripture.generation,
                    revision: b.revision,
                    index: 0,
                };
                self.scripture_command(review.clone(), w, cx).unwrap();
                assert_eq!(self.scripture.browser.selected.len(), 3);
                assert_eq!(
                    value(self.scripture.query.as_ref().unwrap(), cx),
                    "Field 2:1-3"
                );
                assert!(self.scripture_command(review, w, cx).is_err());
                assert_eq!(self.project().shows.len(), shows);
                assert_eq!(self.screen.position, position);
                self.handle(command(Book(0)), w, cx);
                self.handle(command(Chapter(0)), w, cx);
                self.handle(command(Toggle(0)), w, cx);
                assert_eq!(self.scripture.browser.selected.len(), 1);
                self.scripture
                    .query
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Field 2:2-3", w, cx));
                self.handle(command(Action::Compare(i)), w, cx);
            }
            2 => {
                self.handle(command(Find), w, cx);
                assert_eq!(self.scripture.browser.selected, BTreeSet::from([1, 2]));
                assert_eq!(
                    self.scripture.browser.secondary.as_ref().unwrap().name,
                    "Parallel"
                );
                let original = self.screen.position.clone();
                let before = self.project().shows.len();
                self.handle(command(Add { present: false }), w, cx);
                assert_eq!(self.project().shows.len(), before);
                assert!(self.status.contains("No unique match"), "{}", self.status);
                self.handle(command(Action::Tab(Tab::Link)), w, cx);
                self.handle(command(Action::Link(Some(0))), w, cx);
                self.handle(command(Action::Favorite), w, cx);
                self.handle(command(Action::Clear), w, cx);
                self.handle(command(Action::Tab(Tab::Favorites)), w, cx);
                self.handle(command(Action::Recall(0)), w, cx);
                assert_eq!(self.scripture.browser.selected, BTreeSet::from([1, 2]));
                assert_eq!(original, self.screen.position);
                if self.locked {
                    self.handle(Lock, w, cx);
                }
                self.handle(command(Add { present: true }), w, cx);
                assert_eq!(self.project().shows.len(), before + 1, "{}", self.status);
                let live = self.screen.current.as_ref().unwrap();
                assert!(live.layers[0].text.contains("First reading."));
                assert!(live.layers[1].text.contains("Première lecture."));
                self.handle(Move(1), w, cx);
                assert!(
                    self.screen.current.as_ref().unwrap().layers[1]
                        .text
                        .contains("Deuxième lecture.")
                );
                self.handle(command(Action::Clear), w, cx);
                self.handle(command(Action::Tab(Tab::History)), w, cx);
                self.handle(command(Action::Recall(0)), w, cx);
                let i = self
                    .scripture
                    .browser
                    .catalog
                    .paths
                    .iter()
                    .position(|p| edition::title(p) == "Parallel")
                    .unwrap();
                self.handle(command(Action::Compare(i)), w, cx);
                assert!(self.scripture.browser.secondary.is_none());
                let previous = self.screen.position.clone();
                let count = self.project().shows.len();
                self.handle(command(Add { present: false }), w, cx);
                assert_eq!(self.project().shows.len(), count + 1, "{}", self.status);
                assert_eq!(self.show().name(), "Field 2:2–3");
                assert_eq!(self.show().cues.len(), 2);
                assert_eq!(self.screen.position, previous);
                if !self.locked {
                    self.handle(Lock, w, cx);
                }
                self.handle(command(Add { present: true }), w, cx);
                assert!(self.status.contains("Unlock"), "{}", self.status);
                assert_eq!(self.project().shows.len(), count + 1);
                assert_eq!(self.screen.position, previous);
                self.handle(Lock, w, cx);
            }
            3 => {
                self.handle(command(Add { present: true }), w, cx);
                assert_eq!(
                    self.screen.current.as_ref().unwrap().text,
                    "First reading.\nField 2:2",
                    "{}",
                    self.status
                );
                self.handle(Move(1), w, cx);
                assert_eq!(
                    self.screen.current.as_ref().unwrap().text,
                    "Second reading.\nField 2:3"
                );
                std::fs::remove_file(home().join("Operator edition.xml")).unwrap();
                self.scripture = Default::default();
                self.open_scripture(w, cx);
                cx.notify();
            }
            4 => {
                let edition = self.scripture.browser.catalog.active.as_ref().unwrap();
                assert_eq!(edition.name, "Operator edition");
                assert_eq!(edition.verses.len(), 3);
                assert_eq!(self.scripture.shelf.favorites.len(), 1);
                assert_eq!(self.scripture.shelf.history.len(), 2);
                assert_eq!(
                    self.scripture.shelf.favorites[0].parallel,
                    ["Champ 2:2", "Champ 2:3"]
                );
                assert!(self.scripture.browser.secondary.is_none());
                assert_eq!(
                    self.screen.current.as_ref().unwrap().text,
                    "Second reading.\nField 2:3"
                );
                self.scripture_api_check(w, cx);
                self.handle(Drawer("Scripture"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}
