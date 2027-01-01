use super::{Show, V};
use anyhow::{Context as _, Result, ensure};
use std::collections::HashSet;

pub(super) fn writable(v: &V) -> bool {
    v.is_object()
        && ["locked", "readOnly"]
            .iter()
            .all(|k| v.get(*k).is_none_or(|x| x == false))
}
fn list(v: &V) -> Result<&[V]> {
    if v.is_null() {
        return Ok(&[]);
    }
    v.as_array()
        .map(Vec::as_slice)
        .context("Invalid slide or chord list")
}

// A mark is stored on the source, so any protected occurrence of that
// source across any layout must prevent a write. Walk each locked group
// just once, including legacy tuple children and nested/cyclic references.
fn protected(show: &Show) -> Result<HashSet<&str>> {
    let mut blocked = HashSet::new();
    let slides = show.data["slides"].as_object().context("Missing slides")?;
    let layouts = show.data["layouts"]
        .as_object()
        .context("Missing layouts")?;
    for layout in layouts.values() {
        ensure!(layout.is_object(), "Malformed layout");
        for entry in list(&layout["slides"])? {
            let key = entry["id"].as_str().context("Malformed layout reference")?;
            if !writable(layout) || !writable(entry) {
                blocked.insert(key);
            }
            if !entry["children"].is_null() {
                let opts = entry["children"]
                    .as_object()
                    .context("Malformed child options")?;
                for (child, v) in opts {
                    if !v.is_null() && !writable(v) {
                        blocked.insert(child.as_str());
                    }
                }
            }
        }
    }
    for (key, slide) in slides {
        if !writable(slide) {
            blocked.insert(key.as_str());
        }
        for child in list(&slide["children"])? {
            let id = child
                .as_str()
                .or_else(|| child[0].as_str())
                .context("Malformed child reference")?;
            if child[1].is_object() && !writable(&child[1]) {
                blocked.insert(id);
            }
        }
    }
    let mut pending: Vec<_> = blocked.iter().copied().collect();
    while let Some(id) = pending.pop() {
        let Some(slide) = slides.get(id) else {
            continue;
        };
        for child in list(&slide["children"])? {
            if let Some(key) = child.as_str().or_else(|| child[0].as_str())
                && blocked.insert(key)
            {
                pending.push(key);
            }
        }
    }
    Ok(blocked)
}

pub(super) fn check_draft(show: &Show, id: &str, item: usize) -> Result<()> {
    ensure!(
        !protected(show)?.contains(id),
        "This draft is linked to a protected slide"
    );
    let source = &show.data["slides"][id]["items"][item];
    if source.is_null() {
        return Ok(());
    }
    ensure!(writable(source), "This text box is locked");
    for line in list(&source["lines"])? {
        ensure!(
            writable(line) && list(&line["chords"])?.iter().all(writable),
            "A lyric line or annotation is protected"
        );
    }
    Ok(())
}

fn shift_symbol(key: &str, step: i8) -> Option<String> {
    if !key.chars().any(char::is_whitespace) {
        let next = crate::chords::transpose(key, step);
        return (next != key).then_some(next);
    }
    // An imported chord can include padding around a slash. Preserve
    // separators and whitespace, and never replace just half a label.
    let mut next = String::with_capacity(key.len());
    for (n, part) in key.split('/').enumerate() {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return None;
        }
        if n > 0 {
            next.push('/');
            if trimmed.bytes().all(|b| b.is_ascii_digit()) {
                next.push_str(part);
                continue;
            }
        }
        let shifted = crate::chords::transpose(trimmed, step);
        if shifted == trimmed {
            return None;
        }
        let left = part.len() - part.trim_start().len();
        next.push_str(&part[..left]);
        next.push_str(&shifted);
        next.push_str(&part[left + trimmed.len()..]);
    }
    Some(next)
}

// Metadata may use a full mode name rather than a chord symbol. A tempo,
// capo instruction or free-form comment is not a key selector.
pub(super) fn shift_key(key: &str, step: i8) -> Option<String> {
    let text = key.trim();
    if !matches!(text.as_bytes().first().copied(), Some(b'A'..=b'G')) {
        return None;
    }
    let root_len = 1 + text[1..]
        .chars()
        .next()
        .filter(|&c| matches!(c, 'b' | '#' | '♯' | '♭'))
        .map_or(0, char::len_utf8);
    if !matches!(
        text[root_len..].trim().to_ascii_lowercase().as_str(),
        "" | "m" | "maj" | "min" | "major" | "minor"
    ) {
        return None;
    }
    let root = &text[..root_len];
    let offset = key.len() - key.trim_start().len();
    Some(format!(
        "{}{}{}",
        &key[..offset],
        crate::chords::transpose(root, step),
        &key[offset + root_len..]
    ))
}
struct Edit {
    item: usize,
    line: usize,
    mark: usize,
    key: String,
}
pub(super) struct Changes {
    slides: Vec<(String, Vec<Edit>)>,
    key: Option<String>,
    count: usize,
}
impl Changes {
    pub(super) fn plan(show: &Show, step: i8) -> Result<Self> {
        ensure!(
            (1..=11).contains(&step.unsigned_abs()),
            "Choose a shift of 1–11 semitones"
        );
        ensure!(writable(&show.data), "This show is locked or read-only");
        let stamps = &show.data["timestamps"];
        ensure!(
            stamps.is_null() || writable(stamps),
            "Cannot update show timestamps"
        );
        let blocked = protected(show)?;
        let mut slides = vec![];
        let mut count = 0;
        for (id, slide) in show.data["slides"].as_object().context("Missing slides")? {
            let mut edits = vec![];
            for (i, item) in list(&slide["items"])?.iter().enumerate() {
                for (j, line) in list(&item["lines"])?.iter().enumerate() {
                    for (m, mark) in list(&line["chords"])?.iter().enumerate() {
                        let symbol = mark["key"].as_str().context("Missing chord symbol")?;
                        ensure!(
                            symbol.len() <= 256 && mark.get("pos").is_none_or(V::is_u64),
                            "Invalid chord annotation"
                        );
                        let Some(key) = shift_symbol(symbol, step) else {
                            continue;
                        };
                        ensure!(
                            !blocked.contains(id.as_str())
                                && writable(item)
                                && writable(line)
                                && writable(mark),
                            "Unlock chord-bearing slides and text boxes first"
                        );
                        count += 1;
                        ensure!(count <= 200_000, "Too many chord annotations to transpose");
                        edits.push(Edit {
                            item: i,
                            line: j,
                            mark: m,
                            key,
                        });
                    }
                }
            }
            if !edits.is_empty() {
                slides.push((id.clone(), edits));
            }
        }
        ensure!(count > 0, "No transposable chords in this show");
        let meta = &show.data["meta"];
        let key = meta["key"].as_str().and_then(|s| shift_key(s, step));
        ensure!(key.is_none() || writable(meta), "Show key is locked");
        Ok(Self { slides, key, count })
    }

    // The caller commits the plan to the exact snapshot that was checked.
    pub(super) fn apply(self, show: &mut Show) -> usize {
        for (id, edits) in self.slides {
            let items = &mut show.data["slides"][&id]["items"];
            for e in edits {
                items[e.item]["lines"][e.line]["chords"][e.mark]["key"] = V::String(e.key);
            }
        }
        if let Some(key) = self.key {
            show.data["meta"]["key"] = V::String(key);
        }
        self.count
    }
}
