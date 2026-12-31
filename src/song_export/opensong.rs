//! OpenSong stores one lyric block per section, a reference list in
//! <presentation>, and space-aligned chord rows immediately above the words.
use super::{MAX_COLUMN, MAX_LINES, XML_LIMIT, check, metadata, visible};
use crate::{Cue, Show};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};

fn escape(dst: &mut String, text: &str) -> Result<()> {
    check(text, XML_LIMIT)?;
    for c in text.chars() {
        match c {
            '&' => dst.push_str("&amp;"),
            '<' => dst.push_str("&lt;"),
            '>' => dst.push_str("&gt;"),
            '"' => dst.push_str("&quot;"),
            '\'' => dst.push_str("&apos;"),
            '\u{fffe}' | '\u{ffff}' => anyhow::bail!("Invalid XML character in lyrics"),
            _ => dst.push(c),
        }
        ensure!(dst.len() <= XML_LIMIT, "OpenSong exceeds 8 MiB");
    }
    Ok(())
}

fn label(group: &str, used: &mut HashSet<String>, next: &mut HashMap<char, usize>) -> String {
    let group = group.trim();
    let base = group.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &group[base.len()..];
    let prefix = match base.trim().to_ascii_lowercase().as_str() {
        "c" | "chorus" => Some('C'),
        "b" | "bridge" => Some('B'),
        "pre chorus" | "pre-chorus" | "prechorus" | "p" => Some('P'),
        "tag" | "t" => Some('T'),
        "intro" | "i" => Some('I'),
        "outro" | "ending" | "o" | "e" => Some('O'),
        "verse" | "v" | "" => Some('V'),
        _ => None,
    };
    let stem = match prefix {
        Some(tag) => format!("{tag}{number}"),
        None if group.len() <= 120 && group.chars().all(|c| c.is_alphanumeric() || c == '-') => {
            group.to_owned()
        }
        None => String::new(),
    };
    if !stem.is_empty()
        && stem.len() <= 128
        && used.insert(crate::text::group_name(&stem).to_lowercase())
    {
        return stem;
    }
    let prefix = prefix.unwrap_or('V');
    let n = next.entry(prefix).or_default();
    loop {
        *n += 1;
        let tag = format!("{prefix}{n}");
        if used.insert(crate::text::group_name(&tag).to_lowercase()) {
            return tag;
        }
    }
}

fn page(show: &Show, cue: &Cue, dst: &mut String, count: &mut usize) -> Result<()> {
    for layer in visible(show, cue) {
        check(&layer.text, XML_LIMIT)?;
        for (i, line) in layer.text.split('\n').enumerate() {
            let marks = layer.chords.as_ref().map_or(&[][..], |s| s.marks(i));
            if line.trim().is_empty() && marks.is_empty() {
                continue;
            }
            *count += 1;
            ensure!(*count <= MAX_LINES, "Too many lyric lines");
            // Underscores are OpenSong alignment marks, pipes are structural
            // delimiters, and the original FreeShow importer splits on '['.
            ensure!(
                !line.contains(['_', '|', '[']) && !line.contains('\t'),
                "OpenSong reserves underscores, tabs, pipes and brackets. Use ChordPro."
            );
            if !marks.is_empty() {
                ensure!(
                    line == line.trim_start(),
                    "Use ChordPro for chords over indented lyrics"
                );
                let mut row = String::from(".");
                let mut pos = 0;
                for mark in marks {
                    let key = &mark.key;
                    ensure!(
                        !key.chars().any(char::is_whitespace) && !key.contains(['|', '[', '_']),
                        "OpenSong requires single-token chord names. Use ChordPro."
                    );
                    ensure!(
                        mark.pos <= MAX_COLUMN && key.len() <= 1024,
                        "Oversize OpenSong chord row"
                    );
                    ensure!(
                        pos == 0 || mark.pos > pos,
                        "OpenSong chord labels overlap. Use ChordPro to keep both positions."
                    );
                    row.extend(std::iter::repeat_n(' ', mark.pos - pos));
                    row.push_str(key);
                    pos = mark.pos + key.encode_utf16().count();
                }
                escape(dst, &row)?;
                dst.push('\n');
            }
            dst.push(' ');
            // A leading alignment marker prevents common OpenSong readers
            // treating a lyric as a chord row, a comment or a page break.
            let text = line.trim();
            if text.is_empty() || text.starts_with([';', '.']) || text == "---" {
                dst.push('_');
            }
            escape(dst, text)?;
            dst.push('\n');
        }
    }
    Ok(())
}

pub(super) fn render(show: &Show) -> Result<String> {
    let mut lyrics = String::new();
    let mut sequence = Vec::new();
    let mut labels = HashMap::<Vec<&str>, String>::new();
    let mut used = HashSet::new();
    let mut next = HashMap::new();
    let mut count = 0;
    // Group by layout occurrence, not by displayed section name. Child
    // visibility can differ for two references to the same parent slide.
    for occurrence in show.cues.chunk_by(|a, b| a.index == b.index) {
        let pages = occurrence
            .iter()
            .filter(|c| visible(show, c).next().is_some())
            .collect::<Vec<_>>();
        if pages.is_empty() {
            continue;
        }
        let signature = pages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>();
        if let Some(tag) = labels.get(&signature) {
            sequence.push(tag.clone());
            continue;
        }
        let tag = label(&occurrence[0].group, &mut used, &mut next);
        lyrics.push_str(&format!("[{tag}]\n"));
        for (j, cue) in pages.iter().enumerate() {
            if j > 0 {
                lyrics.push_str("||\n");
            }
            page(show, cue, &mut lyrics, &mut count)?;
        }
        lyrics.push('\n');
        labels.insert(signature, tag.clone());
        sequence.push(tag);
    }
    ensure!(count > 0, "The active arrangement has no enabled lyrics");
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<song>\n<title>");
    escape(&mut xml, show.name())?;
    xml.push_str("</title>\n");
    for (key, tag) in [
        ("author", "author"),
        ("copyright", "copyright"),
        ("key", "key"),
        ("CCLI", "ccli"),
        ("number", "hymn_number"),
        ("tempo", "tempo"),
        ("capo", "capo"),
        ("time_sig", "time_sig"),
    ] {
        let value = metadata(show, key);
        if value.is_empty() {
            continue;
        }
        xml.push_str(&format!("<{tag}>"));
        escape(&mut xml, &value)?;
        xml.push_str(&format!("</{tag}>\n"));
    }
    xml.push_str("<presentation>");
    xml.push_str(&sequence.join(" "));
    xml.push_str("</presentation>\n<lyrics>");
    xml.push_str(lyrics.trim_end());
    xml.push_str("</lyrics>\n</song>\n");
    ensure!(xml.len() <= XML_LIMIT, "OpenSong exceeds 8 MiB");
    Ok(xml)
}
