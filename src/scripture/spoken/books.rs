//! Spoken titles are hints for a private review. Match an exact local title
//! first. A translated title requires a unique OSIS identity and one matching
//! local book. Position in the loaded edition never establishes identity.
use super::{Edition, prefix, psalm, tokens};
use crate::library::BIBLE_BOOKS;
use icu_normalizer::DecomposingNormalizer;
use icu_properties::{CodePointSetData, props::Diacritic};
use std::{collections::HashMap, hash::Hash, sync::OnceLock};

fn insert<K: Eq + Hash>(map: &mut HashMap<K, Option<usize>>, key: K, book: usize) {
    map.entry(key)
        .and_modify(|value| {
            if *value != Some(book) {
                *value = None;
            }
        })
        .or_insert(Some(book));
}

fn title(parts: &[String]) -> String {
    let mut value = String::new();
    for (i, part) in parts.iter().enumerate() {
        // "Primera de Juan" and "primeira de João" are numbered
        // letters. A numeric chapter before "de" is not a book prefix.
        if i == 1
            && parts.len() >= 3
            && part == "de"
            && matches!(
                parts[0].as_str(),
                "primera" | "segunda" | "tercera" | "primeira" | "terceira"
            )
        {
            continue;
        }
        if i > 0 {
            value.push(' ');
        }
        if i == 0
            && parts.len() > 1
            && let Some(n) = prefix(part)
        {
            value.push_str(&n.to_string());
        } else {
            value.push_str(psalm(part));
        }
    }
    value
}

// Restrict accent folding to the Latin titles in the table. In particular,
// avoid changing the spelling of an arbitrary non-Latin local book.
fn key(value: &str) -> String {
    if value.is_ascii()
        // Never turn a short abbreviation like "Jo" into Portuguese "Jó".
        || value.chars().count() < 3
        || !value
            .chars()
            .all(|c| c.is_ascii() || matches!(c, '\u{c0}'..='\u{24f}'))
    {
        return value.to_owned();
    }
    let accents = CodePointSetData::new::<Diacritic>();
    DecomposingNormalizer::new_nfd()
        .normalize_iter(value.chars())
        .filter(|c| !accents.contains(*c))
        .collect()
}

#[derive(Default)]
struct Dictionary {
    codes: HashMap<String, Option<usize>>,
    width: usize,
}
fn dictionary() -> &'static Dictionary {
    static BOOKS: OnceLock<Dictionary> = OnceLock::new();
    BOOKS.get_or_init(|| {
        let mut d = Dictionary::default();
        for line in include_str!("books.txt").lines().skip(1) {
            let mut fields = line.split('|');
            let Some(id) = fields.next() else { continue };
            let Some(index) = BIBLE_BOOKS.iter().position(|&(code, _)| code == id) else {
                continue;
            };
            for name in [id, BIBLE_BOOKS[index].1].into_iter().chain(fields) {
                let parts = tokens(name);
                d.width = d.width.max(parts.len());
                insert(&mut d.codes, key(&title(&parts)), index);
            }
        }
        d
    })
}

#[derive(Default)]
pub(super) struct Titles {
    local: HashMap<String, Option<usize>>,
    folded: HashMap<String, Option<usize>>,
    by_code: HashMap<usize, Option<usize>>,
    width: usize,
}
impl Titles {
    pub(super) fn new(edition: &Edition) -> Self {
        let d = dictionary();
        let mut result = Self {
            width: d.width,
            ..Default::default()
        };
        for (i, book) in edition.books.iter().enumerate() {
            let parts = tokens(&book.name);
            if parts.is_empty() {
                continue;
            }
            let label = title(&parts);
            let folded = key(&label);
            if let Some(&Some(code)) = d.codes.get(&folded) {
                insert(&mut result.folded, folded, i);
                insert(&mut result.by_code, code, i);
            }
            result.width = result.width.max(parts.len());
            insert(&mut result.local, label, i);
        }
        result
    }

    pub(super) fn longest(&self, words: &[String]) -> (usize, Option<usize>) {
        let d = dictionary();
        for n in (1..=self.width.min(words.len())).rev() {
            let literal = title(&words[..n]);
            if let Some(&index) = self.local.get(&literal) {
                return (n, index);
            }
            if n > d.width {
                continue;
            }
            let folded = key(&literal);
            if let Some(&index) = self.folded.get(&folded) {
                return (n, index);
            }
            if let Some(&code) = d.codes.get(&folded) {
                return (
                    n,
                    code.and_then(|c| self.by_code.get(&c).copied().flatten()),
                );
            }
        }
        (0, None)
    }
}

#[test]
fn all_titles_resolve_to_their_explicit_osis_code() {
    let names = include_str!("books.txt").lines().skip(1);
    assert_eq!(names.clone().count(), BIBLE_BOOKS.len());
    for (i, line) in names.enumerate() {
        let words = line.split('|').collect::<Vec<_>>();
        assert_eq!(words.len(), 8);
        assert_eq!(words[0], BIBLE_BOOKS[i].0);
        for word in words.into_iter().chain([BIBLE_BOOKS[i].1]) {
            assert_eq!(
                dictionary().codes[&key(&title(&tokens(word)))],
                Some(i),
                "{word}"
            );
        }
    }
}
