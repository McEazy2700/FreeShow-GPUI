use super::*;
use crate::{V, organization::IndexWrite, show::string};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Instant,
};

const MIB: usize = 1024 * 1024;
const FILE_LIMIT: u64 = 4 * 1024 * 1024;
const MAX_COPIES: usize = 8192;
pub(super) const MAX_ARCHIVE: usize = 1000;
const FOCUS: &str = "Too many duplicate candidates • narrow the library filters";
const STALE: &str = "Library copies changed • reload the library and review again";
pub(super) struct Group {
    pub title: String,
    pub rows: Vec<CopyInfo>,
}
pub(super) struct CopyInfo {
    pub index: usize,
    pub text: String,
    pub dates: [i64; 2],
    pub same_as: Option<usize>,
    fingerprint: [u8; 32],
}
#[derive(Default)]
pub(super) struct Review {
    pub groups: Vec<Group>,
    pub count: usize,
}

struct Budget<'a> {
    stop: &'a AtomicBool,
    deadline: Instant,
    files: usize,
    text: usize,
}
impl<'a> Budget<'a> {
    fn new(stop: &'a AtomicBool) -> Self {
        Self {
            stop,
            deadline: Instant::now() + Duration::from_secs(45),
            files: 128 * MIB,
            text: 32 * MIB,
        }
    }
    fn check(&self) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Relaxed),
            "Duplicate review cancelled"
        );
        ensure!(
            Instant::now() < self.deadline,
            "Duplicate review timed out • narrow the filters"
        );
        Ok(())
    }
    fn bytes(&mut self, b: &Book, i: usize) -> Result<Vec<u8>> {
        self.check()?;
        let bytes = b.review_bytes(i, FILE_LIMIT)?;
        self.files = self.files.checked_sub(bytes.len()).context(FOCUS)?;
        Ok(bytes)
    }
}

// FreeShow's cleaning utility removes one to three trailing digits, except
// ranges and longer numbers. Keep chapter-and-verse references separate too.
pub(super) fn normalized(title: &str) -> String {
    let title = title.trim();
    let prefix = title.trim_end_matches(|c: char| c.is_ascii_digit());
    if (1..=3).contains(&(title.len() - prefix.len())) && !prefix.ends_with(['-', ':', '–', '—'])
    {
        prefix.trim_end().to_lowercase()
    } else {
        title.to_lowercase()
    }
}

fn static_text(out: &mut String, mut value: &str, literal: bool) {
    if !literal {
        while let Some((before, rest)) = value.split_once('{') {
            let Some((_, after)) = rest.split_once('}') else {
                break;
            };
            out.push_str(before);
            value = after;
        }
    }
    out.push_str(value)
}

fn slide_text(slide: &V, out: &mut String) -> Result<()> {
    for item in slide["items"].as_array().into_iter().flatten() {
        let literal = item["gpuiLiteral"] == true;
        let mut first = true;
        for line in item["lines"].as_array().into_iter().flatten() {
            let mut text = String::new();
            for part in line["text"].as_array().into_iter().flatten() {
                static_text(&mut text, string(&part["value"]), literal);
            }
            if text.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(if first { "\n\n" } else { "\n" });
            }
            first = false;
            if text.contains("[_VB]") || text.contains("<br>") {
                let text = text.replace("[_VB]", "<br>");
                for (i, s) in text.split("<br>").enumerate() {
                    if i != 0 {
                        out.push_str("<br>");
                    }
                    out.push_str(s.trim());
                }
            } else {
                out.push_str(&text);
            }
            ensure!(
                out.len() <= 128 * 1024,
                "Duplicate candidate text exceeds 128 KiB"
            );
        }
    }
    Ok(())
}

// Use active layout order once per source slide, followed by any unplaced
// slides. Independent show IDs and repeated layout occurrences therefore
// do not prevent a comparison. Never resolve media, widgets or live fields.
pub(super) fn lyrics(data: &V) -> Result<String> {
    let slides = data["slides"]
        .as_object()
        .context("Missing slides in library copy")?;
    let active = string(&data["settings"]["activeLayout"]);
    let mut seen = HashSet::new();
    let mut out = String::new();
    for entry in data["layouts"][active]["slides"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let key = string(&entry["id"]);
        if !seen.insert(key) {
            continue;
        }
        let Some(slide) = slides.get(key) else {
            continue;
        };
        slide_text(slide, &mut out)?;
        for child in slide["children"].as_array().into_iter().flatten() {
            if let Some(key) = child.as_str().or_else(|| child[0].as_str())
                && seen.insert(key)
                && let Some(slide) = slides.get(key)
            {
                slide_text(slide, &mut out)?;
            }
        }
    }
    for (key, slide) in slides {
        if !seen.contains(key.as_str()) {
            slide_text(slide, &mut out)?;
        }
    }
    Ok(out)
}

fn read(b: &Book, index: usize, budget: &mut Budget<'_>) -> Result<CopyInfo> {
    let bytes = budget.bytes(b, index)?;
    let (id, data): (String, V) =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    let e = &b.entries[index];
    ensure!(
        id == e.key
            && data["name"] == e.title
            && string(&data["category"]) == e.category
            && ["private", "locked"]
                .iter()
                .all(|key| data.get(*key).is_none_or(|v| v == false)),
        STALE
    );
    let text = lyrics(&data)?;
    budget.text = budget.text.checked_sub(text.len()).context(FOCUS)?;
    let dates =
        ["modified", "created"].map(|key| data["timestamps"][key].as_i64().unwrap_or_default());
    Ok(CopyInfo {
        index,
        text,
        dates,
        same_as: None,
        fingerprint: Sha256::digest(bytes).into(),
    })
}

pub(super) fn scan(book: &Book, mut scope: Filter, stop: &AtomicBool) -> Result<Review> {
    ensure!(!scope.service, "Choose Shows to review duplicates");
    ensure!(
        scope.query.len() <= 2048 && scope.query.split_whitespace().count() <= 32,
        "Shorten the search"
    );
    scope.history = false;
    let mut budget = Budget::new(stop);
    let mut candidates = BTreeMap::<String, Vec<usize>>::new();
    let mut keys = HashSet::new();
    for e in &book.entries {
        ensure!(keys.insert(&e.key), "Duplicate IDs • refresh the library");
    }
    for i in scope.results(book) {
        budget.check()?;
        let e = &book.entries[i];
        if e.locked
            || book
                .categories
                .get(&e.category)
                .is_some_and(|v| v["isArchive"] == true)
        {
            continue;
        }
        let key = normalized(&e.title);
        if !key.is_empty() {
            candidates.entry(key).or_default().push(i);
        }
    }
    let mut result = Review::default();
    for (title, indices) in candidates {
        if indices.len() < 2 {
            continue;
        }
        result.count += indices.len();
        ensure!(result.count <= MAX_COPIES, FOCUS);
        let mut rows = indices
            .into_iter()
            .map(|i| read(book, i, &mut budget))
            .collect::<Result<Vec<_>>>()?;
        let mut first = HashMap::new();
        for (pos, row) in rows.iter_mut().enumerate() {
            if !row.text.trim().is_empty() {
                let original = *first.entry(row.text.as_str()).or_insert(pos);
                row.same_as = (pos != original).then_some(original);
            }
        }
        result.groups.push(Group { title, rows });
    }
    budget.check()?;
    Ok(result)
}

fn valid_date(ms: i64) -> bool {
    ms > 0 && chrono::DateTime::from_timestamp_millis(ms).is_some()
}

impl Review {
    pub fn suggest(&self, mode: Preset) -> Result<Picked> {
        let mut picked = Picked::new();
        for g in &self.groups {
            let kind = usize::from(mode == Preset::Created);
            let dates = g
                .rows
                .iter()
                .map(|r| r.dates[kind])
                .filter(|&ms| valid_date(ms));
            let keep = if kind == 1 { dates.min() } else { dates.max() };
            for row in &g.rows {
                let date = row.dates[kind];
                let choose = match mode {
                    Preset::Matching => row.same_as.is_some(),
                    _ => valid_date(date) && keep.is_some_and(|best| best != date),
                };
                if choose {
                    picked.insert(row.index);
                    ensure!(
                        picked.len() <= MAX_ARCHIVE,
                        "Over 1,000 suggestions • narrow the filters"
                    );
                }
            }
        }
        Ok(picked)
    }
    pub fn toggle(&self, picked: &mut Picked, group: usize, pos: usize) -> Result<()> {
        let g = self.groups.get(group).context("Review the group again")?;
        let row = g.rows.get(pos).context("Review the copy again")?;
        if !picked.remove(&row.index) {
            ensure!(picked.len() < MAX_ARCHIVE, "Select up to 1,000 copies");
            ensure!(
                g.rows
                    .iter()
                    .any(|r| r.index != row.index && !picked.contains(&r.index)),
                "Keep at least one copy per group"
            );
            picked.insert(row.index);
        }
        Ok(())
    }
    // Recheck the exact bytes of every selected copy AND each survivor in
    // its group. The existing locked library transaction checks the index.
    pub fn stage(
        &self,
        b: &Book,
        picked: &Picked,
        stop: &AtomicBool,
    ) -> Result<(Book, IndexWrite)> {
        ensure!(
            (1..=MAX_ARCHIVE).contains(&picked.len()),
            "Review 1 to 1,000 copies"
        );
        let mut budget = Budget::new(stop);
        let mut rows = Vec::new();
        for g in &self.groups {
            if !g.rows.iter().any(|r| picked.contains(&r.index)) {
                continue;
            }
            ensure!(
                g.rows.iter().any(|r| !picked.contains(&r.index)),
                "Keep at least one copy per group"
            );
            for row in &g.rows {
                let bytes = budget.bytes(b, row.index)?;
                let hash: [u8; 32] = Sha256::digest(bytes).into();
                ensure!(hash == row.fingerprint, STALE);
                if picked.contains(&row.index) {
                    rows.push(row.index);
                }
            }
        }
        ensure!(rows.len() == picked.len(), STALE);
        budget.check()?;
        b.stage_archive(&rows, true)
    }
}
