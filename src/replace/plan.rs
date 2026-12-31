//! Scan each source once. Repeated layout references share the edited item.
//! Only the approved snapshot can be committed.
use super::{Options, Scope};
use crate::{Show, V, json, string};
use anyhow::{Result, ensure};
use std::{collections::HashSet, ops::Range, sync::Arc};

const MAX_LINE: usize = 65536;
const MAX_EDITS: usize = 50_000;
pub(super) struct Plan {
    pub input: Options,
    pub sources: Vec<Arc<Show>>,
    pub outputs: Vec<(usize, Arc<Show>)>,
    pub count: usize,
    pub skipped: usize,
    pub changes: Vec<[String; 3]>,
    extra: usize,
}
fn folded(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}
fn ranges(text: &str, needle: &str, exact: bool, words: bool) -> Vec<Range<usize>> {
    if text.is_empty() || needle.is_empty() {
        return vec![];
    }
    // Unicode lowercasing may change the number of bytes (or even scalars).
    // Record only boundaries between original characters.
    let mut map = vec![];
    let mut lower = String::new();
    let source = if exact {
        text
    } else {
        for (i, ch) in text.char_indices() {
            map.push((lower.len(), i));
            lower.extend(ch.to_lowercase());
        }
        map.push((lower.len(), text.len()));
        lower.as_str()
    };
    let at = |i: usize| {
        if exact {
            Some(i)
        } else {
            map.binary_search_by_key(&i, |p| p.0).ok().map(|k| map[k].1)
        }
    };
    let word = |ch: char| ch.is_alphanumeric() || ch == '_';
    source
        .match_indices(needle)
        .filter_map(|(i, m)| {
            let r = at(i)?..at(i + m.len())?;
            if words
                && (text[..r.start].chars().next_back().is_some_and(word)
                    || text[r.end..].chars().next().is_some_and(word))
            {
                return None;
            }
            Some(r)
        })
        .collect()
}
fn join(text: &str, hits: &[Range<usize>], replacement: &str) -> String {
    let mut result = String::new();
    let mut i = 0;
    for r in hits {
        result.push_str(&text[i..r.start]);
        result.push_str(replacement);
        i = r.end;
    }
    result.push_str(&text[i..]);
    result
}
fn update_runs(line: &mut V, text: &str, hits: &[Range<usize>], replacement: &str) {
    // Apply all ranges in one pass. The first replaced character supplies the
    // style and the remainder of each run keeps its original attributes.
    let mut cursor = 0;
    let mut first = 0;
    let mut discard = 0;
    for run in line["text"].as_array_mut().into_iter().flatten() {
        let Some(before) = run["value"].as_str() else {
            continue;
        };
        let stop = cursor + before.len();
        if !before.is_empty()
            && (cursor < discard || hits.get(first).is_some_and(|r| r.start < stop))
        {
            let mut out = String::new();
            let mut pos = cursor.max(discard).min(stop);
            while let Some(r) = hits.get(first).filter(|r| r.start < stop) {
                out.push_str(&text[pos..r.start]);
                out.push_str(replacement);
                pos = r.end.min(stop);
                discard = r.end;
                first += 1;
            }
            out.push_str(&text[pos..stop]);
            run["value"] = V::String(out);
        }
        cursor = stop;
    }
    if let Some(chords) = line["chords"].as_array_mut() {
        let mut shifts = vec![];
        let (mut pos, mut old, mut new) = (0, 0, 0);
        let len = replacement.encode_utf16().count();
        for r in hits {
            let delta = text[pos..r.start].encode_utf16().count();
            let from = old + delta;
            old = from + text[r.clone()].encode_utf16().count();
            new += delta + len;
            shifts.push((from, old, new));
            pos = r.end;
        }
        for c in chords {
            if c["key"].is_string()
                && let Some(p) = c["pos"].as_u64().and_then(|p| usize::try_from(p).ok())
            {
                let i = shifts.partition_point(|(a, _, _)| *a <= p);
                if i > 0 {
                    let (from, to, after) = shifts[i - 1];
                    let mapped = if p >= to {
                        after.saturating_add(p - to)
                    } else {
                        after - len + (p - from).min(len)
                    };
                    c["pos"] = json!(mapped);
                }
            }
        }
    }
}
impl Plan {
    pub fn valid(&self, shows: &[Arc<Show>], options: &Options) -> bool {
        &self.input == options
            && self.sources.len() == shows.len()
            && self
                .sources
                .iter()
                .zip(shows)
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }
    pub fn make(sources: Vec<Arc<Show>>, input: Options) -> Result<Self> {
        ensure!(
            !input.find.is_empty() && input.find.len() <= 4096 && input.to.len() <= 4096,
            "Enter a search term and use at most 4 KiB per field"
        );
        ensure!(input.find != input.to, "Enter different replacement text");
        let needle = if input.exact {
            input.find.clone()
        } else {
            folded(&input.find)
        };
        let mut p = Self {
            input,
            sources,
            outputs: vec![],
            count: 0,
            skipped: 0,
            changes: vec![],
            extra: 0,
        };
        for i in 0..p.sources.len() {
            if p.input.scope != Scope::Project && i != p.input.show {
                continue;
            }
            let show = p.sources[i].clone();
            if show.data["locked"] == true {
                p.skipped += 1;
                continue;
            }
            let mut locked = HashSet::new();
            for (id, s) in show.data["slides"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, v)| v["locked"] == true)
            {
                locked.insert(id.as_str());
                locked.extend(
                    s["children"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c.as_str().or_else(|| c[0].as_str())),
                );
            }
            let mut updated = None;
            for (id, original) in show.data["slides"].as_object().into_iter().flatten() {
                if p.input.scope == Scope::Slide && id != &p.input.slide {
                    continue;
                }
                if locked.contains(id.as_str()) {
                    p.skipped += 1;
                    continue;
                }
                let label = format!("{}  /  {}", show.name(), string(&original["group"]));
                let mut slide = original.clone();
                let count = p.count;
                if p.input.notes && slide["notes"].is_string() {
                    p.change(
                        &mut slide["notes"],
                        &needle,
                        &format!("{label} · Notes"),
                        false,
                    )?;
                }
                for item in slide
                    .get_mut("items")
                    .and_then(V::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    if item["locked"] == true {
                        p.skipped += 1;
                        continue;
                    }
                    if item["type"] == "table" {
                        for row in item
                            .get_mut("table")
                            .and_then(|v| v.get_mut("rows"))
                            .and_then(V::as_array_mut)
                            .into_iter()
                            .flatten()
                        {
                            for cell in row
                                .get_mut("cells")
                                .and_then(V::as_array_mut)
                                .into_iter()
                                .flatten()
                            {
                                if cell["text"].is_string() {
                                    p.change(&mut cell["text"], &needle, &label, false)?;
                                }
                            }
                        }
                    } else if !matches!(
                        string(&item["type"]),
                        "clock" | "qr_code" | "chart" | "variable"
                    ) {
                        for line in item
                            .get_mut("lines")
                            .and_then(V::as_array_mut)
                            .into_iter()
                            .flatten()
                        {
                            p.change(line, &needle, &label, true)?;
                        }
                    }
                }
                if p.count != count {
                    updated.get_or_insert_with(|| (*show).clone()).data["slides"][id] = slide;
                }
            }
            if let Some(mut s) = updated {
                s.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
                s.compile()?;
                p.outputs.push((i, Arc::new(s)));
            }
        }
        Ok(p)
    }
    fn change(&mut self, value: &mut V, needle: &str, label: &str, rich: bool) -> Result<()> {
        let before: String = if rich {
            value["text"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| string(&r["value"]))
                .collect()
        } else {
            string(value).to_owned()
        };
        if before.is_empty() {
            return Ok(());
        }
        ensure!(
            before.len() <= MAX_LINE,
            "One line exceeds the 64 KiB review limit"
        );
        let hits = ranges(&before, needle, self.input.exact, self.input.words);
        if hits.is_empty() {
            return Ok(());
        }
        self.extra += hits.len() * self.input.to.len();
        ensure!(
            self.extra <= 8 * 1024 * 1024 && self.count + hits.len() <= MAX_EDITS,
            "Too many changes. Choose a narrower scope."
        );
        let after = join(&before, &hits, &self.input.to);
        if before == after {
            return Ok(());
        }
        ensure!(
            after.len() <= MAX_LINE,
            "A replacement would exceed 64 KiB on one line"
        );
        self.count += hits.len();
        if rich {
            update_runs(value, &before, &hits, &self.input.to)
        } else {
            *value = V::String(after.clone())
        }
        if self.changes.len() < 100 {
            self.changes
                .push([label.chars().take(100).collect(), before, after]);
        }
        Ok(())
    }
}
