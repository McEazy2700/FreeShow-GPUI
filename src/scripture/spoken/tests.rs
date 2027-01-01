use super::super::{Browser, Catalog};
use super::{find, numbers, tokens};
use std::path::Path;

fn sample() -> Browser {
    let temp = tempfile::tempdir().unwrap();
    let rows = [
        "John 3:16",
        "John 3:17",
        "John 3:18",
        "John 4:1",
        "John 4:3",
        "1 John 1:4",
        "Jean 3:16",
        "Juan 3:16",
        "João 3:16",
        "Giovanni 3:16",
        "Johannes 3:16",
        "Romans 8:1",
        "Psalms 23:1",
        "Philemon 1:6",
    ]
    .into_iter()
    .enumerate()
    .map(|(n, r)| (r.to_owned(), format!("Sample {n}.")))
    .collect();
    Browser {
        catalog: Catalog::import(temp.path(), Path::new("Sample.xml"), rows).unwrap(),
        ..Default::default()
    }
}

fn labels(browser: &Browser, phrase: &str) -> Vec<String> {
    find(browser.catalog.active.as_ref().unwrap(), phrase)
        .into_iter()
        .map(|s| s.title)
        .collect()
}

#[test]
fn local_edition_names_and_spoken_numbers() {
    let b = sample();
    for (phrase, label) in [
        (
            "Today we read John chapter three verses sixteen through eighteen.",
            "John 3:16-18",
        ),
        ("Jean chapitre trois verset seize", "Jean 3:16"),
        ("Juan capítulo tres versículo dieciséis", "Juan 3:16"),
        ("João capítulo três versículo dezesseis", "João 3:16"),
        ("Johannes Kapitel drei Vers sechzehn", "Johannes 3:16"),
        ("Giovanni capitolo tre versetto sedici", "Giovanni 3:16"),
        ("Johannes hoofdstuk drie vers zestien", "Johannes 3:16"),
        ("Johannes kapittel tre vers seksten", "Johannes 3:16"),
        ("Go to first John one four", "1 John 1:4"),
        ("1st John 1:4", "1 John 1:4"),
        ("John chapter three and verse sixteen", "John 3:16"),
        ("John 316", "John 3:16"),
        ("John 3.16–18", "John 3:16-18"),
        ("The twenty-third Psalm", "Psalms 23"),
        ("the eighth chapter of Romans", "Romans 8"),
        ("verse sixteen of John chapter three", "John 3:16"),
        ("Philemon verse six", "Philemon 1:6"),
    ] {
        assert_eq!(labels(&b, phrase), [label], "{phrase}");
    }
}

#[test]
fn compound_numbers_stop_at_reference_boundaries() {
    for (phrase, n) in [
        ("one hundred and nineteen", 119),
        ("twenty-five", 25),
        ("quatre-vingt-dix-neuf", 99),
        ("trinta e cinco", 35),
        ("ventuno", 21),
        ("einundzwanzig", 21),
        ("treinta y cinco", 35),
        ("vijfentwintig", 25),
        ("tjuefem", 25),
    ] {
        let words = tokens(phrase);
        assert_eq!(numbers::read(&words, 0), Some((n, words.len())), "{phrase}");
    }
}
#[test]
fn drafts_are_private_candidates_until_accepted_and_stale_clicks_fail() {
    let mut b = sample();
    b.search("John 3:16").unwrap();
    assert_eq!(b.selected.len(), 1);
    assert!(b.suggestions.is_empty());
    b.caption("Private introduction. John 3:16, John three sixteen then Romans eight.")
        .unwrap();
    assert_eq!(b.suggestions.len(), 2);
    assert!(b.from_caption && b.selected.is_empty() && b.rows().len() == 0);
    let revision = b.revision;
    b.caption("John 3:17").unwrap();
    assert!(b.review(revision, 0).is_err());
    assert!(b.selected.is_empty());
    b.suggestions[0].rows.clear();
    assert!(b.review(b.revision, 0).is_err());
    b.search("Read John chapter three verses sixteen to eighteen")
        .unwrap();
    assert!(!b.from_caption && b.selected.is_empty());
    assert_eq!(b.review(b.revision, 0).unwrap(), "John 3:16-18");
    assert_eq!(b.selected.len(), 3);
    assert!(b.suggestions.is_empty());
}
#[test]
fn reject_unavailable_ambiguous_and_malformed_passages_and_bound_work() {
    let b = sample();
    for phrase in [
        "John 3:16,404",
        "John 3:17-16",
        "John 3:16-99",
        "John 3:999",
        "John 3:0",
        "John 3 0",
        "John 4:1-3",
        "John chapter three to five",
        "John 3:16-4:1",
        "2 John 3:16",
        "third John 3:16",
        "John chapter zero",
        "https://example.test/John 3:16",
        "{John 3:16}",
        "x\u{0} John 3:16",
    ] {
        assert!(labels(&b, phrase).is_empty(), "{phrase}");
    }
    assert!(labels(&b, &format!("{}John 3:16", "x ".repeat(128))).is_empty());
    assert!(labels(&b, &format!("{} John 3:16", "x".repeat(2048))).is_empty());
    let many = "John 3:16 then John 3:17 then John 3:18 then Jean 3:16 then Juan 3:16 then João 3:16 then Giovanni 3:16 then Johannes 3:16 then Romans 8:1";
    assert_eq!(labels(&b, many).len(), 8);
}

#[test]
fn multilingual_fallback_requires_a_unique_title_in_the_active_edition() {
    let b = sample();
    assert_eq!(labels(&b, "Joao tres dezesseis"), ["João 3:16"]);
    assert_eq!(labels(&b, "Joa\u{303}o três dezesseis"), ["João 3:16"]);
    assert_eq!(labels(&b, "le huitième chapitre de Romains"), ["Romans 8"]);
    assert_eq!(labels(&b, "Roemer acht eins"), Vec::<String>::new());
    assert_eq!(labels(&b, "Römer acht eins"), ["Romans 8:1"]);
    assert_eq!(labels(&b, "Første Johannes en fire"), ["1 John 1:4"]);
    assert_eq!(labels(&b, "I Juan uno cuatro"), ["1 John 1:4"]);
    assert_eq!(labels(&b, "primera de Juan uno cuatro"), ["1 John 1:4"]);
    assert!(labels(&b, "II Juan tres dieciséis").is_empty());
    assert_eq!(labels(&b, "Rom eight one"), ["Romans 8:1"]);
    // Multiple same-code books in this edition must never be resolved by
    // chapter coverage or file position.
    let temp = tempfile::tempdir().unwrap();
    let rows = [
        "Jean 3:16",
        "Juan 4:1",
        "II Timoteo 2:1",
        "Cantar de los Cantares 2:1",
    ]
    .into_iter()
    .map(|r| (r.to_owned(), "Local sample.".to_owned()))
    .collect();
    let pair = Browser {
        catalog: Catalog::import(temp.path(), Path::new("Mixed.xml"), rows).unwrap(),
        ..Default::default()
    };
    assert!(labels(&pair, "John three sixteen").is_empty());
    assert_eq!(labels(&pair, "Jean trois seize"), ["Jean 3:16"]);
    assert_eq!(labels(&pair, "2Tim two one"), ["II Timoteo 2:1"]);
    assert_eq!(labels(&pair, "Second Timothy two one"), ["II Timoteo 2:1"]);
    assert_eq!(
        labels(&pair, "Song of Solomon two one"),
        ["Cantar de los Cantares 2:1"]
    );
}
