use super::*;
use crate::{Cmd, json};

fn install(dir: &Path, name: &str, refs: &[&str]) -> Browser {
    let verses = refs
        .iter()
        .enumerate()
        .map(|(i, r)| (r.to_string(), format!("Sample text {i}")))
        .collect();
    Browser {
        catalog: Catalog::import(dir, Path::new(name), verses).unwrap(),
        ..Default::default()
    }
}

#[test]
fn api_reference_uses_book_identity_even_when_editions_omit_books() {
    let dir = tempfile::tempdir().unwrap();
    let browser = install(
        dir.path(),
        "Study.xml",
        &[
            "Genesis 1:1",
            "John 3:1",
            "John 3:2",
            "John 3:10",
            "John 4:1",
            "1 John 2:2",
            "Jude 1:1",
        ],
    );
    let edition = browser.catalog.active.as_ref().unwrap();
    for (reference, indices) in [
        ("43.3.1, 2,10", vec![1, 2, 3]),
        ("43.3", vec![1, 2, 3]),
        ("43.3.1-2", vec![1, 2]),
        ("John 3:2–4:1", vec![2, 3, 4]),
        ("Joh. 3:1", vec![1]),
        ("1 John 2:2", vec![5]),
        ("62.2.2", vec![5]),
        ("1.1.1", vec![0]),
    ] {
        assert_eq!(
            edition
                .passage_indices(reference)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            indices,
            "{reference}"
        );
    }
    for reference in [
        "Sample text",
        "John",
        "J 1:1",
        "John 3:3",
        "John 3:1.0",
        "John 3:2–1",
        "0.3.1",
        "2.3.1",
        "43.3.1.2",
        "43.3.1,,2",
        "43.3.",
        "43.3.2,",
        "John 3:",
        "/private",
        "{slide_notes}",
    ] {
        assert!(edition.passage_indices(reference).is_err(), "{reference}");
    }
    let duplicate = install(dir.path(), "Bad.xml", &["John 3:1", "John 3:1"]);
    assert!(Passage::start(&duplicate, &Shelf::default(), "43.3.1", true).is_err());
}

#[test]
fn native_edition_load_checks_exact_names_and_defers_preference_until_acceptance() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    install(folder, "Study.xml", &["John 3:1", "John 3:2"]);
    install(folder, "Other.xml", &["Jean 3:1"]);
    let mut shelf = Shelf::default();
    shelf
        .edit(folder, |s| {
            s.comparison = Some(("Study".into(), "Other".into()));
            s.link("Study", "Other", "John", Some("Jean"))
        })
        .unwrap();
    let (_, _, preview) = pending::load(folder, None, "Jean 3:1", false).unwrap();
    assert!(preview.show.is_none());
    let (_, _, passage) = pending::load(folder, Some("Study"), "43.3.1", true).unwrap();
    assert_eq!(passage.reading.parallel, ["Jean 3:1"]);
    assert_eq!(passage.show.unwrap().cues[0].layers.len(), 2);
    assert!(pending::load(folder, Some("Study"), "43.3.2", true).is_err());
    for name in ["study", "Study.xml", "../Study", "https://invalid.invalid"] {
        assert!(pending::load(folder, Some(name), "John 3:1", true).is_err());
    }
    assert_eq!(
        std::fs::read_to_string(folder.join("selected.txt")).unwrap(),
        "Other"
    );
    assert!(Shelf::load(folder).unwrap().history.is_empty());
}

#[test]
fn selectors_never_allow_paths_dynamic_bodies_oversized_or_malformed_requests() {
    for request in [
        json!({"action":"start_scripture","reference":"Test 1:1","play":1}),
        json!({"action":"start_scripture","id":"../a","reference":"Test 1:1"}),
        json!({"action":"start_scripture","reference":"Test 1:1","url":"https://invalid.invalid"}),
        json!({"action":"start_scripture","reference":"x".repeat(513)}),
        json!({"action":"scripture_previous","play":true}),
        json!({"action":"scripture_next","id":"Study"}),
    ] {
        assert!(command(&request).is_err());
    }
    let dir = tempfile::tempdir().unwrap();
    let verses = (1..=251)
        .map(|i| (format!("Test 1:{i}"), "Sample".to_owned()))
        .collect();
    let mut b = Browser {
        catalog: Catalog::import(dir.path(), Path::new("Long.xml"), verses).unwrap(),
        ..Default::default()
    };
    assert!(Passage::start(&b, &Shelf::default(), "Test 1", true).is_err());
    b.catalog.active.as_mut().unwrap().verses[0].1 = "{slide_notes}".into();
    assert!(Passage::start(&b, &Shelf::default(), "Test 1:1", true).is_err());
}

#[test]
fn adjacent_passages_stop_at_boundaries_and_edited_shows_never_resume() {
    assert_eq!(
        adjacent(&BTreeSet::from([1, 2]), 6, false).unwrap(),
        BTreeSet::from([3, 4])
    );
    assert_eq!(
        adjacent(&BTreeSet::from([1, 2]), 6, true).unwrap(),
        BTreeSet::from([0])
    );
    assert!(adjacent(&BTreeSet::from([0]), 3, true).is_err());
    assert!(adjacent(&BTreeSet::from([2]), 3, false).is_err());
    let mut p = Project::empty();
    let reading = Reading::default();
    let mut player = Transport::default();
    player.remember(&reading, &p.shows[0]);
    assert_eq!(player.cached(&reading, &p), Some(0));
    Arc::make_mut(&mut p.shows[0]).data["metadata"] = json!("anything");
    assert_eq!(player.cached(&reading, &p), None);
    p.interchange_data = Some(Arc::new(json!({"manifest":{"project":{"readOnly":true}}})));
    assert!(writable(&p).is_err());
}

impl Desk {
    pub(in crate::scripture) fn scripture_api_check(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert_eq!(crate::operator::DATA.get(), Some(&home()));
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.undo.clone(),
            self.redo.clone(),
            self.scripture.shelf.clone(),
        );
        self.undo.clear();
        self.redo.clear();
        let count = self.project().shows.len();
        let previous = self.screen.position.clone();
        let request = |reference: &str, play: bool| json!({"action":"start_scripture","id":"Operator edition","reference":reference,"play":play});
        let next = json!({"action":"scripture_next"});
        let back = json!({"action":"scripture_previous"});
        let start = request("Field 2:1-2", true);
        self.locked = true;
        assert!(self.api_request(&start, w, cx).is_err());
        self.locked = false;
        self.page = "Edit";
        assert!(self.api_request(&start, w, cx).is_err());
        self.page = "Show";
        assert!(
            self.api_request(&request("First reading", true), w, cx)
                .is_err()
        );
        self.api_request(&request("Field 2:1", false), w, cx)
            .unwrap();
        assert!(self.api_request(&back, w, cx).is_err());
        self.api_request(&next, w, cx).unwrap();
        assert_eq!(self.scripture.browser.selected, BTreeSet::from([1]));
        assert_eq!(self.project().shows.len(), count);
        assert_eq!(self.undo.len(), 0);
        assert_eq!(self.screen.position, previous);
        let stale = pending::Guard::capture(self);
        self.api_request(&start, w, cx).unwrap();
        assert!(!stale.valid(self));
        assert_eq!(
            self.screen.current.as_ref().unwrap().text,
            "Intro.\nField 2:1"
        );
        assert_eq!(self.project().shows.len(), count + 1);
        assert_eq!(self.undo.len(), 1);
        let guard = pending::Guard::capture(self);
        assert!(guard.valid(self));
        self.api_request(&next, w, cx).unwrap();
        assert!(!guard.valid(self));
        assert_eq!(
            self.screen.current.as_ref().unwrap().text,
            "First reading.\nField 2:2"
        );
        self.api_request(&back, w, cx).unwrap();
        self.api_request(&start, w, cx).unwrap();
        assert_eq!(
            self.undo.len(),
            1,
            "Replaying an unchanged passage must not duplicate it"
        );
        self.api_request(&next, w, cx).unwrap();
        self.api_request(&next, w, cx).unwrap();
        assert_eq!(
            self.screen.current.as_ref().unwrap().text,
            "Second reading.\nField 2:3"
        );
        assert!(self.api_request(&next, w, cx).is_err());
        assert_eq!(self.project().shows.len(), count + 2);
        let folder = home().join("scripture");
        assert_eq!(
            Shelf::load(&folder).unwrap().history[0].references,
            ["Field 2:3"]
        );
        self.execute(Cmd::Undo(false), w, cx).unwrap();
        assert_eq!(self.project().shows.len(), count + 1);
        self.execute(Cmd::Undo(true), w, cx).unwrap();
        assert_eq!(self.project().shows.len(), count + 2);
        let (selection, screen, undo, redo, shelf) = saved;
        self.selection = selection;
        self.screen = screen;
        self.undo = undo;
        self.redo = redo;
        self.scripture
            .shelf
            .edit(&folder, |s| {
                *s = shelf;
                Ok(())
            })
            .unwrap();
        self.scripture.transport = Transport::default();
        self.scripture.browser.open(0, 0).unwrap();
        self.changed(w, cx);
        self.sync(cx);
    }
}
