//! Indexed scripture editions. Keep the original wording and reference on disk,
//! build chapter boundaries and the case-insensitive search index once on load.
use crate::{Show, save};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
};

pub(super) type Verses = Vec<(String, String)>;
pub(super) const LIMIT: usize = 250;
const MAX_BYTES: u64 = 128 * 1024 * 1024;

pub(super) struct Chapter {
    pub label: String,
    pub verses: Range<usize>,
}
pub(super) struct Book {
    pub name: String,
    key: String,
    pub chapters: Vec<Chapter>,
}
pub(super) struct Edition {
    pub name: String,
    pub books: Vec<Book>,
    pub verses: Verses,
    text: Vec<String>,
    positions: HashMap<String, usize>,
}

fn compact(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .flat_map(char::to_lowercase)
        .collect()
}
fn key(book: &str, location: &str) -> String {
    format!("{} {}", compact(book), location.to_lowercase())
}
impl Edition {
    /// No prefix guesses or ordinal fallback. Editions can omit books and verses.
    pub fn locate(&self, reference: &str, mapped: Option<&str>) -> Option<usize> {
        let (book, location) = reference.rsplit_once(' ')?;
        let pos = *self.positions.get(&key(mapped.unwrap_or(book), location))?;
        (pos != usize::MAX).then_some(pos)
    }
    fn new(name: String, verses: Verses) -> Result<Self> {
        ensure!(
            !verses.is_empty() && verses.len() <= 200_000,
            "Expected a Bible with verses"
        );
        let mut positions = HashMap::with_capacity(verses.len());
        let mut books = Vec::<Book>::new();
        let mut text = Vec::with_capacity(verses.len());
        for (i, (reference, body)) in verses.iter().enumerate() {
            let (left, verse) = reference
                .rsplit_once(':')
                .context("Invalid verse reference")?;
            let (book, chapter) = left.rsplit_once(' ').context("Invalid chapter reference")?;
            ensure!(
                !book.is_empty()
                    && !chapter.is_empty()
                    && !verse.is_empty()
                    && !body.trim().is_empty(),
                "Incomplete verse"
            );
            ensure!(
                reference.len() <= 336 && body.len() <= 65_536,
                "Oversized verse"
            );
            if books.last().is_none_or(|b| b.name != book) {
                ensure!(books.len() < 500, "Too many books");
                books.push(Book {
                    name: book.into(),
                    key: compact(book),
                    chapters: vec![],
                });
            }
            let chapters = &mut books.last_mut().unwrap().chapters;
            if chapters.last().is_none_or(|c| c.label != chapter) {
                ensure!(chapters.len() < 1000, "Too many chapters in one book");
                chapters.push(Chapter {
                    label: chapter.into(),
                    verses: i..i,
                });
            }
            chapters.last_mut().unwrap().verses.end = i + 1;
            positions
                .entry(key(book, &reference[book.len() + 1..]))
                .and_modify(|i| *i = usize::MAX)
                .or_insert(i);
            text.push(body.to_lowercase());
        }
        Ok(Self {
            name,
            books,
            verses,
            positions,
            text,
        })
    }

    // A bare book or chapter returns every verse. Match exact references,
    // not substrings, so "3:1" never accidentally presents "3:10".
    pub fn find(&self, input: &str) -> Result<(Vec<usize>, bool)> {
        self.search(input, false)
    }
    /// API references must resolve exactly. Never scan verse bodies on the
    /// operator thread or interpret an unknown reference as a phrase search.
    pub fn passage_indices(&self, raw: &str) -> Result<BTreeSet<usize>> {
        let input = self.expand_numbered(raw)?;
        let (rows, exact) = self.search(&input, true)?;
        ensure!(
            exact && (1..=LIMIT).contains(&rows.len()),
            "Choose an exact passage"
        );
        Ok(rows.into_iter().collect())
    }
    fn expand_numbered(&self, raw: &str) -> Result<String> {
        ensure!(
            !raw.trim().is_empty()
                && raw.len() <= 512
                && !raw.chars().any(char::is_control)
                && !raw.contains(['/', '\\', '{', '}']),
            "Invalid scripture reference"
        );
        let raw = raw.trim();
        let mut fields = raw.split('.');
        let first = fields.next().unwrap_or_default().trim();
        if !first.bytes().all(|b| b.is_ascii_digit()) || !raw.contains('.') {
            // Abbreviations such as "Joh." are valid. Never collapse a
            // malformed verse label like "1.0" into a different verse.
            ensure!(
                raw.split_once(':').is_none_or(|(_, v)| !v.contains('.')),
                "Invalid verse number"
            );
            return Ok(raw.into());
        }
        let number = first
            .parse::<usize>()?
            .checked_sub(1)
            .context("Unknown book number")?;
        let (code, title) = crate::library::BIBLE_BOOKS
            .get(number)
            .context("Unknown book number")?;
        let chapter = fields.next().unwrap_or_default().trim();
        let verses = fields.next().map(str::trim);
        ensure!(
            fields.next().is_none()
                && chapter.parse::<u32>().is_ok_and(|n| n > 0)
                && verses
                    .is_none_or(|v| !v.is_empty() && v.split(',').all(|n| !n.trim().is_empty())),
            "Invalid numeric passage"
        );
        let (code, title) = (compact(code), compact(title));
        let mut names = self
            .books
            .iter()
            .filter(|b| b.key == code || b.key == title);
        let name = &names
            .next()
            .context("Book not identified in this edition. Use its local name.")?
            .name;
        ensure!(names.next().is_none(), "Ambiguous book number");
        Ok(match verses {
            Some(list) => format!("{name} {chapter}:{list}"),
            None => format!("{name} {chapter}"),
        })
    }
    fn search(&self, input: &str, strict: bool) -> Result<(Vec<usize>, bool)> {
        ensure!(input.len() <= 512, "Use a shorter search");
        let query = compact(input).replace(['–', '—'], "-");
        if query.is_empty() {
            return Ok((vec![], false));
        }
        let full = self
            .books
            .iter()
            .filter_map(|b| {
                let tail = query.strip_prefix(&b.key)?;
                (tail.is_empty() || tail.starts_with(|c: char| c.is_ascii_digit()))
                    .then_some((b, tail))
            })
            .max_by_key(|(b, _)| b.key.len());
        // Accept an unambiguous abbreviation followed by a reference.
        // Never guess between similarly named books for a live passage.
        let abbreviation = if full.is_none() {
            if let Some((at, _)) = query
                .char_indices()
                .skip_while(|(_, c)| c.is_ascii_digit())
                .find(|(_, c)| c.is_ascii_digit())
            {
                let (key, tail) = query.split_at(at);
                let mut candidates = self.books.iter().filter(|book| book.key.starts_with(key));
                let first = candidates.next();
                ensure!(
                    candidates.next().is_none(),
                    "Ambiguous book name. Type the full name."
                );
                first.map(|book| (book, tail))
            } else {
                None
            }
        } else {
            None
        };
        let Some((book, tail)) = full.or(abbreviation) else {
            ensure!(!strict, "Unknown book");
            let phrase = input
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            return Ok((
                self.text
                    .iter()
                    .enumerate()
                    .filter_map(|(i, t)| t.contains(&phrase).then_some(i))
                    .collect(),
                false,
            ));
        };
        if strict {
            ensure!(
                !tail.is_empty() && self.books.iter().filter(|b| b.key == book.key).count() == 1,
                "Choose a unique book and chapter"
            );
        }
        if tail.is_empty() {
            return Ok((
                book.chapters
                    .iter()
                    .flat_map(|c| c.verses.clone())
                    .collect(),
                false,
            ));
        }
        ensure!(!tail.ends_with([',', ';']), "Incomplete passage");
        let locate = |chapter: &str, verse: Option<&str>| -> Result<Range<usize>> {
            let ch = book
                .chapters
                .iter()
                .find(|ch| ch.label == chapter)
                .context("Unknown chapter")?;
            if strict {
                ensure!(
                    book.chapters.iter().filter(|c| c.label == chapter).count() == 1,
                    "Ambiguous chapter"
                );
            }
            let Some(v) = verse else {
                return Ok(ch.verses.clone());
            };
            if strict {
                let index = self
                    .locate(&format!("{} {chapter}:{v}", book.name), None)
                    .context("Unknown or ambiguous verse")?;
                ensure!(ch.verses.contains(&index), "Unknown verse");
                return Ok(index..index + 1);
            }
            let i = ch
                .verses
                .clone()
                .find(|&i| {
                    self.verses[i]
                        .0
                        .rsplit_once(':')
                        .is_some_and(|(_, n)| n.eq_ignore_ascii_case(v))
                })
                .context("Unknown verse")?;
            Ok(i..i + 1)
        };
        let mut selected = BTreeSet::new();
        let mut chapter_hint = None;
        for part in tail.split_inclusive([',', ';']) {
            let item = part.trim_end_matches([',', ';']);
            let (a, b) = item
                .split_once('-')
                .map_or((item, None), |(a, b)| (a, Some(b)));
            let (chapter, verse) = a.split_once(':').map_or_else(
                || chapter_hint.map_or((a, None), |ch| (ch, Some(a))),
                |(ch, v)| (ch, Some(v)),
            );
            let first = locate(chapter, verse)?;
            chapter_hint = verse.map(|_| chapter);
            let end = if let Some(last) = b {
                let (ch, v) = last.split_once(':').map_or_else(
                    || {
                        if verse.is_some() {
                            (chapter, Some(last))
                        } else {
                            (last, None)
                        }
                    },
                    |(ch, v)| (ch, Some(v)),
                );
                chapter_hint = v.map(|_| ch);
                locate(ch, v)?.end
            } else {
                first.end
            };
            ensure!(first.start < end, "Reversed verse range");
            ensure!(!strict || end - first.start <= LIMIT, "Passage too long");
            selected.extend(first.start..end);
            ensure!(!strict || selected.len() <= LIMIT, "Passage too long");
            if part.ends_with(';') {
                chapter_hint = None;
            }
        }
        Ok((selected.into_iter().collect(), true))
    }

    pub fn passage(&self, selected: &BTreeSet<usize>) -> Result<Show> {
        ensure!(
            !selected.is_empty() && selected.len() <= LIMIT,
            "Select 1 to {LIMIT} verses"
        );
        let mut slides = vec![];
        for &i in selected {
            let (reference, text) = self.verses.get(i).context("Verse is no longer available")?;
            for part in split(text) {
                ensure!(slides.len() < 2000, "Choose a shorter passage");
                slides.push((reference.as_str(), format!("{part}\n{reference}")));
            }
        }
        let first = slides[0].0;
        let last = slides.last().unwrap().0;
        let title = if selected.len() == 1 {
            first.to_owned()
        } else if selected.len() == selected.last().unwrap() - selected.first().unwrap() + 1 {
            let end = if first.rsplit_once(':').map(|p| p.0) == last.rsplit_once(':').map(|p| p.0) {
                last.rsplit_once(':').unwrap().1
            } else {
                last
            };
            format!("{first}–{end}")
        } else {
            format!("{first} + {} more", selected.len() - 1)
        };
        let refs = slides
            .iter()
            .map(|(r, t)| (*r, t.as_str()))
            .collect::<Vec<_>>();
        let mut show = Show::new(&title, &refs);
        show.data["origin"] = json!("scripture");
        show.data["meta"]["title"] = json!(title);
        show.data["meta"]["version"] = json!(self.name);
        for cue in &show.cues {
            let lines = show.data["slides"][&cue.id]["items"][0]["lines"]
                .as_array_mut()
                .unwrap();
            for line in lines.iter_mut() {
                line["text"][0]["style"] = json!("font-size:76px;color:#ffffff;");
            }
            lines.last_mut().unwrap()["text"][0]["style"] =
                json!("font-size:56px;color:#ffffff;font-weight:bold;");
        }
        show.compile()?;
        Ok(show)
    }
}

// Prefer whitespace near the column limit but also support languages without
// inter-word spaces. Slice only at UTF-8 boundaries.
pub(super) fn split(mut text: &str) -> Vec<&str> {
    let mut parts = vec![];
    while let Some((end, _)) = text.char_indices().nth(140) {
        let cut = text[..end]
            .rfind(char::is_whitespace)
            .filter(|&n| n >= end / 2)
            .unwrap_or(end);
        parts.push(text[..cut].trim_end());
        text = text[cut..].trim_start();
    }
    if !text.is_empty() {
        parts.push(text);
    }
    parts
}

#[derive(Default)]
pub(super) struct Catalog {
    pub paths: Vec<PathBuf>,
    pub active: Option<Edition>,
}
pub(super) fn title(path: &Path) -> &str {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    stem.strip_prefix("edition-").unwrap_or(stem)
}
pub(super) fn paths(folder: &Path) -> Result<Vec<PathBuf>> {
    if !folder.try_exists()? {
        return Ok(vec![]);
    }
    let mut paths = vec![];
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let p = entry.path();
        if entry.file_type()?.is_file()
            && p.extension().is_some_and(|x| x == "json")
            && p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("edition-"))
        {
            paths.push(p);
        }
    }
    paths.sort();
    Ok(paths)
}
pub(super) fn read(path: &Path) -> Result<Edition> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a local scripture edition"
    );
    let bytes = crate::text::read(path, MAX_BYTES / (1024 * 1024))?;
    Edition::new(title(path).into(), serde_json::from_str(&bytes)?)
}
impl Catalog {
    pub fn open(folder: &Path, requested: Option<&Path>) -> Result<Self> {
        let paths = paths(folder)?;
        if paths.is_empty() {
            return Ok(Self::default());
        }
        let mut failures = vec![];
        if let Some(path) = requested {
            ensure!(
                paths.iter().any(|p| p == path),
                "Edition is no longer installed"
            );
            let active = read(path)?;
            save(&folder.join("selected.txt"), active.name.as_bytes())?;
            return Ok(Self {
                paths,
                active: Some(active),
            });
        }
        let last = crate::text::read(&folder.join("selected.txt"), 1).unwrap_or_default();
        let preferred = paths.iter().position(|p| title(p) == last);
        for i in preferred
            .into_iter()
            .chain((0..paths.len()).filter(|&i| Some(i) != preferred))
        {
            match read(&paths[i]) {
                Ok(edition) => {
                    return Ok(Self {
                        paths,
                        active: Some(edition),
                    });
                }
                Err(e) => failures.push(e.to_string()),
            }
        }
        anyhow::bail!("Cannot open saved Bible: {}", failures[0]);
    }
    pub fn import(folder: &Path, path: &Path, verses: Verses) -> Result<Self> {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let name: String = stem
            .chars()
            .take(48)
            .map(|c| {
                if c.is_alphanumeric() || " -_.".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = if name.trim().is_empty() {
            "Bible"
        } else {
            name.trim()
        };
        let mut edition = Edition::new(name.to_string(), verses)?;
        fs::create_dir_all(folder)?;
        let bytes = serde_json::to_vec(&edition.verses)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "Bible exceeds 128 MiB");
        let mut staged = tempfile::NamedTempFile::new_in(folder)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        for number in 1..=1000 {
            let label = if number == 1 {
                name.to_owned()
            } else {
                format!("{name} ({number})")
            };
            let dest = folder.join(format!("edition-{label}.json"));
            match staged.persist_noclobber(&dest) {
                Ok(_) => {}
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    staged = e.file;
                    if !dest.symlink_metadata()?.is_file()
                        || dest.metadata()?.len() != bytes.len() as u64
                        || fs::read(&dest)? != bytes
                    {
                        continue;
                    }
                }
                Err(e) => return Err(e.error.into()),
            }
            edition.name = label;
            save(&folder.join("selected.txt"), edition.name.as_bytes())?;
            return Ok(Self {
                paths: paths(folder)?,
                active: Some(edition),
            });
        }
        anyhow::bail!("Too many editions with this file name")
    }
}
