//! FreeShow Text Editor notation. Use an escaped empty line (a single
//! backslash) for a line break inside a box and [#0] for a non-text slide.
//! Speaker notes are never copied into an existing show's public text.
use super::*;
use std::collections::HashMap;
pub(super) const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_PAGES: usize = 5000;
#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Textbox {
    pub language: String,
    pub raw: String,
}
#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Page {
    pub boxes: Vec<Textbox>,
    pub notes: Option<String>,
}
#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Group {
    pub label: String,
    pub pages: Vec<Page>,
}
#[derive(Default, Clone)]
pub(super) struct Document {
    pub groups: Vec<Group>,
    pub meta: HashMap<&'static str, String>,
}
fn escaped(line: &str) -> bool {
    line == "---"
        || line.starts_with("[#")
        || repeat(line).is_some()
        || (line.starts_with('[') && line.ends_with(']'))
}
fn repeat(line: &str) -> Option<usize> {
    let count = line
        .trim()
        .strip_prefix(['x', 'X', 'х', 'Х'])?
        .parse()
        .ok()?;
    (1..=9).contains(&count).then_some(count)
}
fn encode_label(label: &str) -> String {
    label
        .replace('\\', "\\\\")
        .replace(']', "\\]")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}
fn decode_label(label: &str) -> String {
    let mut text = String::new();
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next_if(|c| matches!(c, 'n' | 'r' | ']' | '\\'))
        {
            text.push(match next {
                'n' => '\n',
                'r' => '\r',
                c => c,
            });
        } else {
            text.push(c);
        }
    }
    text
}
pub(super) fn indices(slide: &V) -> Vec<usize> {
    slide["items"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, t)| {
            (t["lines"].is_array()
                && matches!(string(&t["type"]), "" | "text")
                && !t["src"].is_string())
            .then_some(i)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}
impl Document {
    pub(super) fn existing(s: &Show) -> Result<Self> {
        let mut doc = Self::default();
        let mut size = 0;
        ensure!(
            s.cues.len() <= MAX_PAGES,
            "Quick edit supports up to 5,000 slides"
        );
        for c in &s.cues {
            let slide = &s.data["slides"][&c.id];
            if !c.child {
                let label = string(&slide["group"]);
                size += label.len();
                doc.groups.push(Group {
                    label: label.to_owned(),
                    ..Default::default()
                });
            }
            let mut page = Page::default();
            let indexes = indices(slide);
            ensure!(
                indexes.len() <= 64,
                "Quick edit supports up to 64 boxes per slide"
            );
            for i in indexes {
                let t = &slide["items"][i];
                let language = string(&t["language"]);
                ensure!(
                    language.len() <= 64 && !language.contains([']', '\r', '\n']),
                    "Unsupported language tag"
                );
                let l = c
                    .layers
                    .iter()
                    .find(|l| l.item == i)
                    .context("Text box missing")?;
                let raw = chords::encode(&l.text, l.chords.as_deref());
                size += raw.len() + language.len();
                page.boxes.push(Textbox {
                    raw,
                    language: language.into(),
                });
            }
            ensure!(size <= MAX_TEXT, "Quick edit text exceeds 2 MiB");
            doc.groups
                .last_mut()
                .context("Missing parent slide")?
                .pages
                .push(page);
        }
        Ok(doc)
    }
    pub(super) fn encode(&self) -> Result<String> {
        let mut pages = vec![];
        if !self.meta.is_empty() {
            let mut meta = self
                .meta
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>();
            meta.sort();
            pages.push(meta.join("\n"));
        }
        for g in &self.groups {
            for (i, page) in g.pages.iter().enumerate() {
                let mut lines = vec![];
                if i == 0 {
                    let mut name = encode_label(&g.label);
                    if name.starts_with('#') {
                        name.insert(0, '\\');
                    }
                    lines.push(format!("[{name}]"));
                }
                if page.boxes.is_empty() {
                    lines.push("[#0]".into());
                }
                for (n, b) in page.boxes.iter().enumerate() {
                    if page.boxes.len() > 1 || !b.language.is_empty() {
                        let lang = if b.language.is_empty() {
                            String::new()
                        } else {
                            format!(":{}", b.language)
                        };
                        lines.push(format!("[#{}{lang}]", n + 1));
                    }
                    for line in b.raw.split('\n') {
                        lines.push(if line.is_empty() {
                            "\\".into()
                        } else if escaped(line) {
                            format!("\\.{line}")
                        } else {
                            line.to_owned()
                        });
                    }
                }
                if let Some(notes) = &page.notes {
                    lines.push("---".into());
                    lines.extend(notes.split('\n').map(str::to_owned));
                }
                pages.push(lines.join("\n"));
            }
        }
        let raw = pages.join("\n\n");
        ensure!(raw.len() <= MAX_TEXT, "Quick edit text exceeds 2 MiB");
        Ok(raw)
    }
}
pub(super) fn global_group(label: &str) -> Option<&'static str> {
    let key = label
        .trim()
        .trim_matches(|c: char| c.is_ascii_digit())
        .trim()
        .replace([' ', '_', '-'], "")
        .to_lowercase();
    Some(match key.as_str() {
        "intro" => "intro",
        "verse" => "verse",
        "chorus" => "chorus",
        "prechorus" => "pre_chorus",
        "bridge" => "bridge",
        "tag" => "tag",
        "break" => "break",
        "outro" => "outro",
        "ending" => "ending",
        "refrain" => "refrain",
        "instrumental" => "instrumental",
        "interlude" => "interlude",
        "solo" => "solo",
        "postchorus" => "post_chorus",
        "vamp" => "vamp",
        _ => return None,
    })
}
fn metadata(line: &str) -> Option<(&'static str, String)> {
    let (key, v) = line.split_once([':', '='])?;
    let key = [
        "title",
        "author",
        "artist",
        "composer",
        "copyright",
        "publisher",
        "CCLI",
        "number",
        "license",
        "key",
        "year",
        "notes",
    ]
    .into_iter()
    .find(|k| k.eq_ignore_ascii_case(key.trim()))?;
    Some((key, v.trim().to_owned()))
}
fn heading(first: &str, new: bool) -> Option<String> {
    let h = first.trim();
    if let Some(inner) = h.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        && !inner.starts_with('#')
    {
        let mut escaped = false;
        for ch in inner.chars() {
            if !escaped && ch == ']' {
                return None;
            }
            escaped = !escaped && ch == '\\';
        }
        let label = decode_label(inner.strip_prefix("\\#").map_or(inner, |_| &inner[1..]));
        return Some(if new && !label.is_empty() {
            crate::text::group_name(&label)
        } else {
            label
        });
    }
    if new {
        let label = h.strip_suffix(':').unwrap_or(h).trim();
        if global_group(label).is_some() {
            return Some(label.to_owned());
        }
    }
    None
}
fn parse_page(lines: &[&str]) -> Result<Page> {
    let mut page = Page::default();
    let mut entries: Vec<(&str, Vec<&str>)> = vec![];
    let mut no_text = false;
    for (n, &line) in lines.iter().enumerate() {
        if line == "---" {
            page.notes = Some(lines[n + 1..].join("\n"));
            break;
        }
        if n == 0 && line == "[#0]" {
            no_text = true;
            continue;
        }
        ensure!(!no_text, "Replace [#0] with your text to add a text box");
        if let Some(t) = line.strip_prefix("[#") {
            let (header, tail) = t.split_once(']').context("Unclosed text box header")?;
            let (num, lang) = header.split_once(':').unwrap_or((header, ""));
            ensure!(
                num.parse::<usize>().ok() == Some(entries.len() + 1)
                    && entries.len() < 64
                    && lang.len() <= 64,
                "Use sequential box numbers from [#1] to [#64]"
            );
            entries.push((lang, vec![]));
            if tail.trim().is_empty() {
                continue;
            }
            entries.last_mut().unwrap().1.push(tail.trim_start());
        } else {
            if entries.is_empty() {
                entries.push(("", vec![]));
            }
            let text = if line == "\\" {
                ""
            } else {
                line.strip_prefix("\\.").unwrap_or(line)
            };
            entries.last_mut().unwrap().1.push(text);
        }
    }
    if entries.is_empty() && !no_text {
        entries.push(("", vec![]));
    }
    for (lang, lines) in entries {
        let raw = lines.join("\n");
        page.boxes.push(Textbox {
            language: lang.into(),
            raw,
        });
    }
    Ok(page)
}
pub(super) fn parse(raw: &str, new: bool) -> Result<Document> {
    ensure!(raw.len() <= MAX_TEXT, "Quick edit text exceeds 2 MiB");
    ensure!(
        !raw.contains('\0') && raw.lines().take(60_001).count() <= 60_000,
        "Invalid or excessive quick edit text"
    );
    let mut doc = Document::default();
    let normalized = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut explicit = false;
    let mut repeats = vec![];
    let mut count = 0;
    for (index, block) in normalized.split("\n\n").enumerate() {
        let mut lines = block.trim_matches('\n').split('\n').collect::<Vec<_>>();
        if lines == [""] {
            continue;
        }
        if new && index == 0 {
            let mut used = 0;
            for (key, value) in lines.iter().map_while(|line| metadata(line)) {
                doc.meta.insert(key, value);
                used += 1;
            }
            lines.drain(..used);
        }
        if lines.is_empty() {
            continue;
        }
        let header = heading(lines[0], new);
        if header.is_some() {
            lines.remove(0);
            explicit = true;
        }
        let times = if !lines.contains(&"---")
            && let Some(n) = lines.last().and_then(|s| repeat(s))
        {
            lines.pop();
            n
        } else {
            1
        };
        let page = parse_page(&lines).with_context(|| format!("Check slide {}", index + 1))?;
        if header.is_some() || doc.groups.is_empty() || (new && !explicit) {
            doc.groups.push(Group {
                label: header.unwrap_or_else(|| "Verse".into()),
                pages: vec![],
            });
            repeats.push(1);
        }
        let group = doc.groups.last_mut().unwrap();
        group.pages.push(page);
        if times > 1 {
            *repeats.last_mut().unwrap() = times;
        }
        count += 1;
        ensure!(count <= MAX_PAGES, "Quick edit supports up to 5,000 slides");
    }
    ensure!(!doc.groups.is_empty(), "Add at least one slide");
    if new && !explicit {
        // Count repeated blocks in one pass. Fuzzy matches must never link
        // two verses that differ by only one word.
        let mut counts = HashMap::new();
        for g in &doc.groups {
            *counts.entry(&g.pages).or_insert(0usize) += 1;
        }
        let chorus = doc
            .groups
            .iter()
            .map(|g| counts[&g.pages] > 1)
            .collect::<Vec<_>>();
        for (g, repeated) in doc.groups.iter_mut().zip(chorus) {
            if repeated {
                g.label = "Chorus".into();
            }
        }
    }
    ensure!(
        doc.groups
            .iter()
            .zip(&repeats)
            .map(|(g, n)| g.pages.len() * n)
            .sum::<usize>()
            <= MAX_PAGES,
        "Too many repeated slides"
    );
    let lines = doc
        .groups
        .iter()
        .zip(&repeats)
        .map(|(g, n)| {
            g.pages
                .iter()
                .flat_map(|p| &p.boxes)
                .map(|b| b.raw.split('\n').count())
                .sum::<usize>()
                * n
        })
        .sum::<usize>();
    ensure!(lines <= 60_000, "Too many lines after expanding repeats");
    doc.groups = doc
        .groups
        .into_iter()
        .zip(repeats)
        .flat_map(|(g, n)| std::iter::repeat_n(g, n))
        .collect();
    Ok(doc)
}
