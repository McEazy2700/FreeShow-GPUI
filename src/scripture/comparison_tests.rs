use super::{
    Browser, Catalog, Imported,
    saved::{Reading, Shelf},
};
use crate::{Project, Show, dynamic::Source};
use std::{collections::BTreeSet, path::Path, sync::Arc};

fn paired(folder: &Path) -> Browser {
    let secondary = Catalog::import(
        folder,
        Path::new("Français.xml"),
        vec![
            ("Champ 2:2".into(), "Deux.".into()),
            ("Champ 2:3".into(), "Trois.".into()),
            ("Field 3:10".into(), "Dix.".into()),
        ],
    )
    .unwrap()
    .active;
    let catalog = Catalog::import(
        folder,
        Path::new("English.xml"),
        vec![
            ("Field 2:1".into(), "One.".into()),
            ("Field 2:2".into(), "Two.".into()),
            ("Field 2:3".into(), "Three.".into()),
            ("Field 3:1".into(), "Wrong chapter.".into()),
            ("Field 3:10".into(), "Ten.".into()),
        ],
    )
    .unwrap();
    Browser {
        catalog,
        secondary,
        ..Default::default()
    }
}
fn linked() -> Shelf {
    let mut shelf = Shelf::default();
    shelf
        .link("English", "Français", "Field", Some("Champ"))
        .unwrap();
    shelf
}

#[test]
fn comparison_never_guesses_by_position_prefix_or_duplicate_name() {
    let temp = tempfile::tempdir().unwrap();
    let mut browser = paired(temp.path());
    let b = browser.secondary.as_ref().unwrap();
    assert_eq!(b.locate("field 3:10", None), Some(2));
    assert_eq!(b.locate("Field 3:1", None), None);
    let shelf = linked();
    browser.search("Field 2:1-2").unwrap();
    assert!(shelf.reading(&browser, &browser.selected).is_err());
    browser.search("Field 2:2").unwrap();
    assert!(
        Shelf::default()
            .reading(&browser, &browser.selected)
            .is_err()
    );
    assert_eq!(
        shelf.reading(&browser, &browser.selected).unwrap().parallel,
        ["Champ 2:2"]
    );
    let duplicate = Catalog::import(
        temp.path(),
        Path::new("Ambiguous.xml"),
        vec![
            ("Book 1:1".into(), "One".into()),
            ("Book 1:1".into(), "Another".into()),
        ],
    )
    .unwrap()
    .active
    .unwrap();
    assert_eq!(duplicate.locate("Book 1:1", None), None);
}

#[test]
fn native_dual_text_roundtrip_preserves_numbered_dynamic_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut browser = paired(dir.path());
    browser.search("Field 2:2-3").unwrap();
    let entry = linked().reading(&browser, &browser.selected).unwrap();
    let show = browser.show(&entry).unwrap();
    assert_eq!(show.name(), "Field 2:2–3");
    assert_eq!(show.cues.len(), 2);
    assert_eq!(show.data["reference"]["data"]["translations"], 2);
    assert_eq!(
        show.data["reference"]["data"]["verses"],
        crate::json!([[2, 3]])
    );
    let mut s = Show::parse(std::str::from_utf8(&show.export().unwrap()).unwrap()).unwrap();
    assert_eq!(show.data, s.data);
    let layers = &s.cues[0].layers;
    assert_eq!(layers.len(), 2);
    assert!(layers[0].text.contains("Two.\nField 2:2"));
    assert!(layers[1].text.contains("Deux.\nChamp 2:2"));
    for cue in &s.cues {
        s.data["slides"][&cue.id]["items"] = crate::json!([crate::show::make_item(
            "{scripture_text} • {scripture2_text} • {scripture2_name} • {scripture2_book} • {scripture2_reference} • {scripture2_reference_last|more}"
        )]);
    }
    s.compile().unwrap();
    let mut project = Project::empty();
    project.shows[0] = Arc::new(s);
    let source = Source::new(&project, 0, 0, true).unwrap();
    let now = chrono::Local::now();
    assert_eq!(
        source.resolve(0, now, None).text,
        "Two. • Deux. • Français • Champ • Champ 2:2 • more"
    );
    assert_eq!(
        source.resolve(1, now, None).text,
        "Three. • Trois. • Français • Champ • Champ 2:3 • Champ 2:2–3"
    );
}

#[test]
fn translated_split_is_bounded_by_verse_and_unicode_safe() {
    let dir = tempfile::tempdir().unwrap();
    let mut browser = paired(dir.path());
    let long = "視".repeat(325);
    browser.secondary.as_mut().unwrap().verses[0].1 = long.clone();
    browser.search("Field 2:2-3").unwrap();
    let show = browser
        .show(&linked().reading(&browser, &browser.selected).unwrap())
        .unwrap();
    assert_eq!(show.cues.len(), 4);
    let combined = show.cues[..3]
        .iter()
        .map(|c| {
            assert!(c.layers[0].text.starts_with("Two."));
            c.layers[1].text.lines().next().unwrap()
        })
        .collect::<String>();
    assert_eq!(combined, long);
    assert!(show.cues[3].layers[0].text.starts_with("Three."));
    assert!(show.cues[3].layers[1].text.starts_with("Trois."));
}

#[test]
fn favorites_and_history_reopen_exact_pairs_without_copying_verse_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = paired(dir.path());
    b.search("Field 2:2-3").unwrap();
    let mut shelf = linked();
    let entry = shelf.reading(&b, &b.selected).unwrap();
    shelf
        .edit(dir.path(), |s| {
            assert!(s.toggle(entry.clone())?);
            s.record(entry.clone());
            s.record(entry.clone());
            s.comparison = Some(("English".into(), "Français".into()));
            Ok(())
        })
        .unwrap();
    let bytes = std::fs::read_to_string(dir.path().join("readings.json")).unwrap();
    assert!(!bytes.contains("Deux.") && !bytes.contains("Three."));
    let mut reopened = Shelf::load(dir.path()).unwrap();
    assert!(reopened.is_favorite(&b));
    assert_eq!(reopened.history.len(), 1);
    assert_eq!(reopened.favorites, reopened.history);
    assert!(Imported::recall(dir.path(), reopened.favorites[0].clone()).is_ok());
    b.open(0, 1).unwrap();
    reopened.favorites[0].restore(&mut b, &reopened).unwrap();
    assert_eq!(b.chapter, 0);
    assert_eq!(b.selected, BTreeSet::from([1, 2]));
    reopened.link("English", "Français", "Field", None).unwrap();
    assert!(!reopened.is_favorite(&b));
    assert!(entry.restore(&mut b, &reopened).is_err());
    assert!(!reopened.toggle(entry.clone()).unwrap());
    assert!(reopened.favorites.is_empty());
    let mut bogus = entry;
    bogus.other = Some("../English".into());
    assert!(Imported::recall(dir.path(), bogus).is_err());
}

#[test]
fn recent_history_keeps_latest_distinct_entries_and_failed_save_is_atomic() {
    let mut shelf = Shelf::default();
    for i in 1..=110 {
        shelf.record(Reading {
            edition: "Test".into(),
            references: vec![format!("Field 1:{i}")],
            ..Default::default()
        });
    }
    assert_eq!(shelf.history.len(), 100);
    let old = shelf.history[99].clone();
    shelf.record(old.clone());
    assert_eq!(shelf.history[0], old);
    assert_eq!(shelf.history.len(), 100);
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(
        shelf
            .edit(file.path(), |s| {
                s.history.clear();
                Ok(())
            })
            .is_err()
    );
    assert_eq!(shelf.history.len(), 100);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("readings.json"), br#"{"history":[{}]}"#).unwrap();
    assert!(Shelf::load(dir.path()).is_err());
}

#[test]
fn explicit_offset_is_scoped_to_pair_book_and_chapter_and_resets_when_relinked() {
    let dir = tempfile::tempdir().unwrap();
    let b = paired(dir.path());
    let secondary = b.secondary.as_ref().unwrap();
    let mut shelf = linked();
    assert!(shelf.secondary("English", secondary, "Field 2:1").is_none());
    shelf
        .edit(dir.path(), |s| {
            assert_eq!(s.shift("English", "Français", "Field", "2", 1)?, 1);
            Ok(())
        })
        .unwrap();
    let mut shelf = Shelf::load(dir.path()).unwrap();
    assert_eq!(
        shelf
            .secondary("English", secondary, "Field 2:1")
            .unwrap()
            .0,
        "Champ 2:2"
    );
    assert_eq!(shelf.offset("English", "Français", "Field", "3"), 0);
    assert_eq!(shelf.offset("Other", "Français", "Field", "2"), 0);
    assert!(shelf.secondary("English", secondary, "Field 2:3").is_none());
    assert!(
        shelf
            .secondary("English", secondary, "Field 2:1a")
            .is_none()
    );
    assert!(
        shelf
            .shift("English", "Français", "Field", "2", 250)
            .is_err()
    );
    assert_eq!(
        shelf.shift("English", "Français", "Field", "2", 0).unwrap(),
        0
    );
    assert_eq!(
        shelf
            .shift("English", "Français", "Field", "2", -1)
            .unwrap(),
        -1
    );
    assert!(shelf.secondary("English", secondary, "Field 2:1").is_none());
    shelf.link("English", "Français", "Field", None).unwrap();
    assert_eq!(shelf.offset("English", "Français", "Field", "2"), 0);
}

#[test]
fn reference_metadata_uses_chapter_lists_and_preserves_non_numeric_verse_labels() {
    let dir = tempfile::tempdir().unwrap();
    let mut b = Browser {
        catalog: Catalog::import(
            dir.path(),
            Path::new("Test.xml"),
            vec![
                ("Field 2:1".into(), "One.".into()),
                ("Field 2:2a".into(), "Two A.".into()),
                ("Field 3:1".into(), "One again.".into()),
            ],
        )
        .unwrap(),
        ..Default::default()
    };
    b.selected = BTreeSet::from([0, 1, 2]);
    let show = b
        .show(&Shelf::default().reading(&b, &b.selected).unwrap())
        .unwrap();
    let data = &show.data["reference"]["data"];
    assert_eq!(data["chapter"], 2);
    assert_eq!(data["verses"], crate::json!([[1, "2a"], [1]]));
    assert_eq!(data["translations"], 1);
}
