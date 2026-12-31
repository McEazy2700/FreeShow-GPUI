//! Songbook conversion to the same grouped pages, UTF-16 chord positions and
//! linked arrangement references used by the native OpenLyrics importer.
use super::{Line, Result, Show, Song, V, ensure, inline_chords, json};
use anyhow::Context as _;
use std::collections::HashMap;

pub(crate) fn heading(raw: &str) -> Option<String> {
    let title = raw.trim().trim_matches(['[', ']', ':', '(', ')']).trim();
    if title.len() > 64 {
        return None;
    }
    let key = title.trim_end_matches(|c: char| c.is_ascii_digit());
    let suffix = title[key.len()..].trim();
    let label = match key
        .trim()
        .to_lowercase()
        .replace(['-', ' ', '_'], "")
        .as_str()
    {
        "strophe" | "verse" | "vers" | "v" => "V",
        "chorus" | "refrain" | "c" => "C",
        "intro" | "i" => "I",
        "prechorus" | "prerefrain" | "p" => "P",
        "bridge" | "b" => "B",
        "part" | "tag" | "teil" | "t" => "T",
        "outro" | "ending" | "end" | "e" | "o" | "coda" => "E",
        "postchorus" => "Post-Chorus",
        "interlude" | "zwischenspiel" | "break" | "instrumental" => "Break",
        "solo" => "Solo",
        "vamp" => "Vamp",
        _ => return None,
    };
    if key.trim().len() == 1 && suffix.is_empty() && raw.trim() == key.trim() {
        return None;
    }
    Some(format!("{label}{suffix}"))
}

#[derive(Default)]
pub(crate) struct Words {
    value: Song,
    group: String,
    grouped: bool,
    bytes: usize,
    lines: usize,
    sizes: HashMap<String, (usize, usize)>,
}
impl Words {
    pub fn section(&mut self, code: &str, grouped: bool) -> Result<()> {
        self.split()?;
        ensure!(code.len() <= 128, "Section name too long");
        self.group = code.to_owned();
        self.grouped = grouped;
        Ok(())
    }
    pub fn split(&mut self) -> Result<()> {
        if self.value.pending.lines.is_empty() {
            return Ok(());
        }
        ensure!(
            self.value.page_count < 1024,
            "More than 1,024 slides in a song"
        );
        let size = self
            .sizes
            .entry(super::group_name(&self.group).to_lowercase())
            .or_default();
        size.0 += 1;
        size.1 += self
            .value
            .pending
            .lines
            .iter()
            .map(|l| l.text.len() + 128 + l.chords.len() * 120)
            .sum::<usize>();
        self.value.finish(&self.group, self.grouped)
    }
    pub fn line(&mut self, text: &str, chords: bool, marks: &[(usize, String)]) -> Result<()> {
        self.lines += 1;
        self.bytes += text.len();
        ensure!(
            self.lines <= 8192 && self.bytes <= 1024 * 1024 && text.len() <= 32768,
            "Excessive song text"
        );
        let mut line = if chords {
            inline_chords(text)
        } else {
            Line {
                text: text.to_owned(),
                ..Default::default()
            }
        };
        if !marks.is_empty() {
            let len = line.text.encode_utf16().count();
            for (pos, key) in marks {
                ensure!(key.len() <= 128, "Chord label too long");
                line.chord((*pos).min(len), key);
            }
        }
        ensure!(line.chords.len() <= 256, "Too many chord labels");
        self.value.pending.lines.push(line);
        Ok(())
    }
    pub fn finish(
        mut self,
        name: &str,
        order: &str,
        origin: &str,
        meta: V,
        notes: &str,
    ) -> Result<Show> {
        self.split()?;
        ensure!(
            name.len() <= 4096 && notes.len() <= 65536,
            "Song metadata too long"
        );
        let fallback = self
            .value
            .groups
            .iter()
            .flat_map(|g| &g.pages)
            .flat_map(|p| &p.lines)
            .map(|l| l.text.trim())
            .find(|t| !t.is_empty())
            .unwrap_or("Untitled")
            .chars()
            .take(128)
            .collect::<String>();
        let title = if name.trim().is_empty() {
            &fallback
        } else {
            name.trim()
        };
        let mut expanded = (0, 0);
        let mut sequence = Vec::new();
        for key in order.split_whitespace() {
            ensure!(
                sequence.len() < 2048 && key.len() <= 128,
                "Invalid verse order"
            );
            let mut code = key.to_owned();
            let normalized = super::group_name(key).to_lowercase();
            if !self.sizes.contains_key(&normalized) && !key.ends_with(|c: char| c.is_ascii_digit())
            {
                code.push('1');
            }
            if let Some(&(pages, bytes)) = self.sizes.get(&super::group_name(&code).to_lowercase())
            {
                expanded.0 += pages;
                expanded.1 += bytes;
                ensure!(
                    expanded.0 <= 4096 && expanded.1 <= 8 * 1024 * 1024,
                    "Song arrangement too large"
                );
            }
            sequence.push(code);
        }
        let mut show = self.value.build(title, &sequence.join(" "))?;
        show.data["origin"] = json!(origin);
        show.data["meta"] = meta;
        show.data["meta"]["title"] = json!(title);
        for field in ["number", "CCLI"] {
            if let Some(v) = show.data["meta"][field]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
            {
                show.data["quickAccess"][field] = json!(v);
            }
        }
        let layout = show.layout().to_owned();
        show.data["layouts"][layout]["notes"] = json!(notes);
        Ok(show)
    }
}

pub(crate) fn openlp(raw: &str, order: &str, title: &str, meta: V, notes: &str) -> Result<Show> {
    let doc = roxmltree::Document::parse_with_options(
        raw,
        roxmltree::ParsingOptions {
            nodes_limit: 20000,
            ..Default::default()
        },
    )?;
    let root = doc.root_element();
    ensure!(root.has_tag_name("song"), "Expected OpenLP song");
    let lyrics = root
        .children()
        .find(|n| n.has_tag_name("lyrics"))
        .context("Missing lyrics")?;
    let mut words = Words::default();
    for verse in lyrics.children().filter(|n| n.has_tag_name("verse")) {
        let code = format!(
            "{}{}",
            verse.attribute("type").unwrap_or("v"),
            verse.attribute("label").unwrap_or("1")
        );
        words.section(&code, true)?;
        let body = verse
            .children()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>();
        let body = body
            .replace("<p style=\"page-break-after: always;\" />", "\n[---]\n")
            .replace("<p style=\"page-break-after: always;\"/>", "\n[---]\n");
        for line in body.lines().map(str::trim) {
            if line.is_empty() || line == "[---]" {
                words.split()?;
                continue;
            }
            let mut line = line.to_owned();
            for tag in [
                "b", "i", "u", "st", "su", "sb", "r", "w", "y", "bl", "g", "pk", "o", "br",
            ] {
                line = line
                    .replace(&format!("{{{tag}}}"), "")
                    .replace(&format!("{{/{tag}}}"), "");
            }
            words.line(&line, true, &[])?;
        }
    }
    words.finish(title, order, "openlp", meta, notes)
}
pub(crate) fn labelled(
    text: &str,
    title: &str,
    origin: &str,
    meta: V,
    notes: &str,
) -> Result<Show> {
    let mut words = Words::default();
    let mut first = true;
    let mut current = "Verse".to_string();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || matches!(line, "--" | "---" | "[---]") || line.contains('\u{e000}') {
            words.split()?;
            first = true;
            continue;
        }
        if let Some(code) = heading(line) {
            current = code;
            words.section(&current, false)?;
        } else if first && origin == "softprojector" {
            current = line.into();
            words.section(&current, false)?;
        } else {
            if first {
                words.section(&current, false)?;
            }
            words.line(line, false, &[])?;
        }
        first = false;
    }
    words.finish(title, "", origin, meta, notes)
}
