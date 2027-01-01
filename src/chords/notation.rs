//! FreeShow persists UTF-16 code-unit offsets, GPUI shapes UTF-8 byte
//! offsets. Keep the conversion explicit and never split a scalar value.
use crate::{Show, id};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub pos: usize,
    pub key: String,
}
#[derive(Clone, Debug)]
pub struct Sheet(pub Vec<Vec<Mark>>, bool);
impl Sheet {
    pub fn read(item: &V) -> Option<Arc<Self>> {
        let lines = item["lines"].as_array()?;
        if !lines
            .iter()
            .any(|l| l["chords"].as_array().is_some_and(|v| !v.is_empty()))
        {
            return None;
        }
        let rows = lines
            .iter()
            .map(|l| {
                let mut marks = l["chords"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| {
                        let key = c["key"].as_str()?.trim();
                        if key.is_empty() {
                            return None;
                        }
                        Some(Mark {
                            pos: c["pos"].as_u64().unwrap_or(0) as usize,
                            key: key.replace(['\r', '\n'], " "),
                        })
                    })
                    .collect::<Vec<_>>();
                marks.sort_by_key(|m| m.pos);
                marks
            })
            .collect();
        Some(Arc::new(Self(rows, true)))
    }
    pub fn marks(&self, index: usize) -> &[Mark] {
        self.0.get(index).map_or(&[], Vec::as_slice)
    }
}
pub fn offsets<'a>(
    text: &'a str,
    marks: &'a [Mark],
) -> impl Iterator<Item = (usize, &'a Mark)> + 'a {
    let mut scalars = text.char_indices().peekable();
    let mut units = 0;
    marks.iter().map(move |m| {
        while let Some(&(_, c)) = scalars.peek() {
            if units + c.len_utf16() > m.pos {
                break;
            }
            units += c.len_utf16();
            scalars.next();
        }
        (scalars.peek().map_or(text.len(), |(i, _)| *i), m)
    })
}
pub fn encode(text: &str, sheet: Option<&Sheet>) -> String {
    text.split('\n')
        .enumerate()
        .map(|(n, text)| inline(text, sheet.map_or(&[], |s| s.marks(n))))
        .collect::<Vec<_>>()
        .join("\n")
}
fn literal(out: &mut String, text: &str) {
    for ch in text.chars() {
        if matches!(ch, '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
}
fn inline(text: &str, marks: &[Mark]) -> String {
    let mut output = String::new();
    let mut prev = 0;
    for (byte, mark) in offsets(text, marks) {
        literal(&mut output, &text[prev..byte]);
        output.push('[');
        literal(&mut output, &mark.key);
        output.push(']');
        prev = byte;
    }
    literal(&mut output, &text[prev..]);
    output
}
pub fn parse_line(src: &str) -> (String, Vec<Mark>) {
    let mut text = String::new();
    let mut units = 0;
    let mut marks = vec![];
    let mut token = None::<String>;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        let c = if c == '\\' && matches!(chars.peek(), Some('[' | ']' | '\\' | '#' | '{')) {
            chars.next().unwrap()
        } else if c == '[' && token.is_none() {
            token = Some(String::new());
            continue;
        } else if c == ']'
            && let Some(raw) = token.take()
        {
            if raw.trim().is_empty() {
                text.push_str("[]");
                units += 2;
            } else {
                marks.push(Mark {
                    pos: units,
                    key: raw.trim().to_owned(),
                });
            }
            continue;
        } else {
            c
        };
        if let Some(t) = token.as_mut() {
            t.push(c);
        } else {
            text.push(c);
            units += c.len_utf16();
        }
    }
    if let Some(t) = token {
        text.push('[');
        text.push_str(&t);
    }
    (text, marks)
}
// A partially typed annotation must not leak into audience text when
// switching slides triggers an automatic commit.
fn complete(src: &str) -> bool {
    let mut pending = false;
    let mut empty = true;
    let mut chars = src.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
                empty = false;
            }
            '[' if pending => return false,
            '[' => {
                pending = true;
                empty = true;
            }
            ']' if pending => {
                if empty {
                    return false;
                }
                pending = false;
            }
            '\n' if pending => return false,
            _ => {
                empty &= c.is_whitespace();
            }
        }
    }
    !pending
}
pub fn parse(src: &str) -> (String, Sheet) {
    let (lines, marks): (Vec<_>, Vec<_>) = src.split('\n').map(parse_line).unzip();
    (lines.join("\n"), Sheet(marks, complete(src)))
}
pub fn apply(item: &mut V, sheet: &Sheet) -> Result<()> {
    ensure!(
        sheet.1,
        "Finish the chord in brackets or escape the opening bracket with a backslash"
    );
    let lines = item["lines"].as_array_mut().context("Choose a text box")?;
    ensure!(
        lines.len() == sheet.0.len(),
        "Chord lines no longer match the text"
    );
    for (line, marks) in lines.iter_mut().zip(&sheet.0) {
        ensure!(line.is_object(), "Malformed text line");
        let old = line["chords"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        // Match surviving marks by anchor and key before reusing their IDs.
        // Preserve extension fields from imported shows, too.
        let mut by_pos = HashMap::new();
        let mut by_key = HashMap::new();
        for (i, c) in old.iter().enumerate().rev() {
            if let (Some(pos), Some(key)) = (c["pos"].as_u64(), c["key"].as_str()) {
                by_pos.insert(pos as usize, i);
                by_key.insert(key, i);
            }
        }
        let mut used = HashSet::new();
        let len = line["text"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["value"].as_str())
            .map(|s| s.encode_utf16().count())
            .sum::<usize>();
        let mut updated = vec![];
        for (i, m) in marks.iter().enumerate() {
            let matching = [
                by_pos.get(&m.pos).copied(),
                by_key.get(m.key.as_str()).copied(),
                Some(i),
            ]
            .into_iter()
            .flatten()
            .find(|j| old.get(*j).is_some_and(|c| c.is_object()) && used.insert(*j));
            let mut c = matching.map_or_else(|| json!({"id":id()}), |j| old[j].clone());
            if c["id"].as_str().is_none_or(str::is_empty) {
                c["id"] = json!(id());
            }
            let existing = c["pos"].as_u64().unwrap_or(0) as usize;
            if !(existing > len && m.pos == len && c["key"] == m.key) {
                c["pos"] = json!(m.pos);
            }
            c["key"] = json!(m.key);
            updated.push(c);
        }
        if !updated.is_empty() || line["chords"].is_array() {
            line["chords"] = V::Array(updated);
        }
    }
    Ok(())
}

// Ordinary text edits leave marks in unchanged prefixes and suffixes attached
// to their original lyric, even as UTF-16 and UTF-8 lengths change differently.
pub fn reanchor(line: &mut V, before: &str, prefix: usize, end: usize, inserted: &str) {
    let Some(chords) = line.get_mut("chords").and_then(V::as_array_mut) else {
        return;
    };
    let left = before[..prefix].encode_utf16().count();
    let right = left + before[prefix..end].encode_utf16().count();
    let after = left + inserted.encode_utf16().count();
    for chord in chords {
        if chord["key"].is_string()
            && let Some(pos) = chord["pos"].as_u64()
        {
            let pos = pos as usize;
            let new = if pos >= right {
                after.saturating_add(pos - right)
            } else {
                pos.min(after)
            };
            if new != pos {
                chord["pos"] = json!(new);
            }
        }
    }
}

const SHARP: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const FLAT: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
];
fn root(s: &str) -> Option<(i16, &str)> {
    let n: i16 = match s.as_bytes().first()? {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let suffix = &s[1..];
    if let Some(after) = suffix.strip_prefix(['#', '♯']) {
        Some((n + 1, after))
    } else if let Some(after) = suffix.strip_prefix(['b', '♭']) {
        Some((n - 1, after))
    } else {
        Some((n, suffix))
    }
}
fn valid_suffix(mut s: &str) -> bool {
    while !s.is_empty() {
        if let Some(rest) =
            s.strip_prefix(|c: char| c.is_ascii_digit() || "#b♯♭()Δø°+-,.−".contains(c))
        {
            s = rest;
            continue;
        }
        let Some(rest) = [
            "maj", "min", "aug", "dim", "sus", "add", "alt", "omit", "no", "m", "M",
        ]
        .iter()
        .find_map(|prefix| s.strip_prefix(*prefix)) else {
            return false;
        };
        s = rest;
    }
    true
}
fn is_symbol(key: &str) -> bool {
    let mut parts = key.split('/');
    let Some((_, tail)) = parts.next().and_then(root) else {
        return false;
    };
    valid_suffix(tail)
        && parts.all(|p| {
            !p.is_empty()
                && (p.bytes().all(|b| b.is_ascii_digit())
                    || root(p).is_some_and(|(_, s)| valid_suffix(s)))
        })
}
pub fn transpose(key: &str, step: i8) -> String {
    if step == 0 || !is_symbol(key) {
        return key.to_owned();
    }
    let scale = if step > 0 { SHARP } else { FLAT };
    key.split('/')
        .map(|part| match root(part) {
            Some((n, s)) => format!(
                "{}{s}",
                scale[(n + i16::from(step)).rem_euclid(12) as usize]
            ),
            None => part.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("/")
}
pub fn transpose_text(text: &str, step: i8) -> String {
    let (text, mut sheet) = parse(text);
    for mark in sheet.0.iter_mut().flatten() {
        mark.key = transpose(&mark.key, step);
    }
    encode(&text, Some(&sheet))
}
pub fn transpose_show(show: &mut Show, step: i8) -> Result<usize> {
    use crate::position::writable;
    ensure!(writable(&show.data), "This show is locked or read-only");
    // Transposition affects all layouts, including inactive ones. Gather
    // protected references before mutating any key or chord-bearing source.
    let mut locked = HashSet::new();
    for layout in show.data["layouts"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        for entry in layout["slides"].as_array().into_iter().flatten() {
            if (!writable(layout) || !writable(entry))
                && let Some(id) = entry["id"].as_str()
            {
                locked.insert(id.to_owned());
            }
            if let Some(children) = entry["children"].as_object() {
                locked.extend(
                    children
                        .iter()
                        .filter(|(_, v)| !writable(v))
                        .map(|(id, _)| id.clone()),
                );
            }
        }
    }
    let slides = show.data["slides"].as_object_mut().context("No slides")?;
    let protected: HashSet<_> = slides
        .iter()
        .filter(|(id, s)| !writable(s) || locked.contains(*id))
        .flat_map(|(id, s)| {
            std::iter::once(id.clone()).chain(
                s["children"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().or_else(|| v[0].as_str()).map(String::from)),
            )
        })
        .collect();
    let mut changes = vec![];
    // Visit source slides once, regardless of repeated layout references.
    for (key, slide) in slides.iter() {
        for (i, item) in slide["items"].as_array().into_iter().flatten().enumerate() {
            for (j, line) in item["lines"].as_array().into_iter().flatten().enumerate() {
                for (k, c) in line["chords"].as_array().into_iter().flatten().enumerate() {
                    if let Some(symbol) = c["key"].as_str() {
                        let next = transpose(symbol, step);
                        if symbol != next {
                            ensure!(
                                !protected.contains(key)
                                    && writable(item)
                                    && writable(line)
                                    && writable(c),
                                "Unlock chord-bearing slides and text boxes first"
                            );
                            changes.push((key.clone(), i, j, k, next));
                        }
                    }
                }
            }
        }
    }
    let n = changes.len();
    ensure!(n > 0, "No transposable chords in this show");
    for (key, i, j, k, symbol) in changes {
        slides[&key]["items"][i]["lines"][j]["chords"][k]["key"] = json!(symbol);
    }
    if let Some(key) = show.data["meta"]["key"].as_str() {
        show.data["meta"]["key"] = json!(transpose(key, step));
    }
    Ok(n)
}

// Import a pasted lead sheet without guessing at bracket directives or
// removing arbitrary uppercase text. Detection runs only on explicit request.
pub fn detect(text: &str) -> Result<String> {
    let mut lines = text.split('\n').peekable();
    let mut out = vec![];
    let mut found = false;
    while let Some(line) = lines.next() {
        let keys = line.split_whitespace().collect::<Vec<_>>();
        if keys.is_empty() || !keys.iter().all(|s| is_symbol(s)) {
            out.push(line.to_owned());
            continue;
        }
        let mut marks = vec![];
        let mut pos = 0;
        let mut word = false;
        for ch in line.chars() {
            if ch.is_whitespace() {
                word = false;
            } else if !word {
                marks.push(Mark {
                    pos,
                    key: keys[marks.len()].to_owned(),
                });
                word = true;
            }
            pos += if ch == '\t' { 4 } else { ch.len_utf16() };
        }
        let next = lines.peek().copied().unwrap_or("");
        let mut body = String::new();
        if !next.trim().is_empty() && !next.split_whitespace().all(is_symbol) {
            let (text, original) = parse_line(lines.next().unwrap());
            body = text;
            marks.extend(original);
            marks.sort_by_key(|m| m.pos);
        }
        out.push(inline(&body, &marks));
        found = true;
    }
    ensure!(found, "No standalone chord rows found");
    Ok(out.join("\n"))
}
