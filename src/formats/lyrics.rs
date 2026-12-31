//! OpenLyrics 0.8 interchange. Emit only active, enabled lyric layers and
//! chord annotations. Stage notes and private production cues stay private.
use super::{HashMap, Result, Show, V, ensure, string};
const LIMIT: usize = 8 * 1024 * 1024;
fn escaped(out: &mut String, raw: &str) -> Result<()> {
    for c in raw.chars() {
        ensure!(out.len() < LIMIT, "OpenLyrics export exceeds 8 MiB");
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\r' | '\t' => out.push(c),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {
                anyhow::bail!("Invalid XML control character in lyrics")
            }
            c => out.push(c),
        }
    }
    Ok(())
}
fn code(group: &str) -> char {
    let lower = group.trim().to_ascii_lowercase();
    let label = lower.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
    match label {
        "intro" | "i" => 'i',
        "chorus" | "c" => 'c',
        "bridge" | "b" => 'b',
        "prechorus" | "pre chorus" | "pre-chorus" | "p" => 'p',
        "tag" | "t" => 't',
        "outro" | "ending" | "e" => 'e',
        _ => 'v',
    }
}
fn author(xml: &mut String, label: &str, name: &str) -> Result<()> {
    if !name.is_empty() {
        xml.push_str(&format!("<author type=\"{label}\">"));
        escaped(xml, name)?;
        xml.push_str("</author>");
    }
    Ok(())
}
fn properties(s: &Show, order: &str) -> Result<String> {
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    xml.push_str(&format!("<song xmlns=\"http://openlyrics.info/namespace/2009/song\" version=\"0.8\" createdIn=\"FreeShow GPUI\" modifiedIn=\"FreeShow GPUI\" modifiedDate=\"{now}\"><properties><titles><title>"));
    escaped(&mut xml, s.name())?;
    xml.push_str("</title></titles>");
    let meta = &s.data["meta"];
    let words = string(&meta["author"]);
    let music = meta["composer"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| string(&meta["artist"]));
    if !words.is_empty() || !music.is_empty() {
        xml.push_str("<authors>");
        author(&mut xml, "words", words)?;
        author(&mut xml, "music", music)?;
        xml.push_str("</authors>");
    }
    for (key, tag) in [
        ("copyright", "copyright"),
        ("CCLI", "ccliNo"),
        ("key", "key"),
    ] {
        let value = match &meta[key] {
            V::String(s) => s.to_owned(),
            V::Number(n) => n.to_string(),
            _ => continue,
        };
        if !value.is_empty() {
            xml.push_str(&format!("<{tag}>"));
            escaped(&mut xml, &value)?;
            xml.push_str(&format!("</{tag}>"));
        }
    }
    xml.push_str("<verseOrder>");
    xml.push_str(order);
    xml.push_str("</verseOrder>");
    if let Some(number) = meta["number"].as_str().filter(|v| !v.is_empty()) {
        xml.push_str("<songbooks><songbook name=\"FreeShow\" entry=\"");
        escaped(&mut xml, number)?;
        xml.push_str("\"/></songbooks>");
    }
    xml.push_str("</properties><lyrics>");
    Ok(xml)
}
fn page(out: &mut String, cue: &crate::Cue) -> Result<()> {
    out.push_str("<lines>");
    let mut first = true;
    for layer in cue
        .layers
        .iter()
        .filter(|l| l.editable && l.image.is_none())
    {
        for (line_idx, text) in layer.text.split('\n').enumerate() {
            if !first {
                out.push_str("<br/>");
            }
            first = false;
            let marks = layer.chords.as_ref().map_or(&[][..], |s| s.marks(line_idx));
            let mut offset = 0;
            let mut utf16 = 0;
            let mut chars = text.char_indices().peekable();
            for mark in marks {
                while let Some(&(_, c)) = chars.peek() {
                    if utf16 + c.len_utf16() > mark.pos {
                        break;
                    }
                    utf16 += c.len_utf16();
                    chars.next();
                }
                let end = chars.peek().map_or(text.len(), |(i, _)| *i);
                escaped(out, &text[offset..end])?;
                offset = end;
                out.push_str("<chord name=\"");
                escaped(out, &mark.key)?;
                out.push_str("\"/>");
            }
            escaped(out, &text[offset..])?;
            ensure!(out.len() <= LIMIT, "OpenLyrics export exceeds 8 MiB");
        }
    }
    out.push_str("</lines>");
    Ok(())
}

pub(crate) fn openlyrics(show: &Show) -> Result<Vec<u8>> {
    let mut labels = HashMap::new();
    let mut used = HashMap::<char, usize>::new();
    let mut order = Vec::new();
    let mut verses = String::new();
    let mut cues = show.cues.iter().peekable();
    while let Some(cue) = cues.next() {
        let mut pages = vec![cue];
        while cues.peek().is_some_and(|c| c.index == cue.index) {
            pages.push(cues.next().unwrap());
        }
        pages.retain(|p| {
            !p.disabled
                && p.layers.iter().any(|l| {
                    l.editable
                        && l.image.is_none()
                        && (!l.text.trim().is_empty() || l.chords.is_some())
                })
        });
        if pages.is_empty() {
            continue;
        }
        let signature = pages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>();
        if let Some(label) = labels.get(&signature) {
            order.push(String::clone(label));
            continue;
        }
        let prefix = code(&cue.group);
        let count = used.entry(prefix).or_default();
        *count += 1;
        let label = format!("{prefix}{count}");
        verses.push_str(&format!("<verse name=\"{label}\">"));
        for page_cue in &pages {
            page(&mut verses, page_cue)?;
        }
        verses.push_str("</verse>");
        labels.insert(signature, label.clone());
        order.push(label);
    }
    ensure!(
        !order.is_empty(),
        "The active arrangement has no enabled lyrics"
    );
    let mut xml = properties(show, &order.join(" "))?;
    xml.push_str(&verses);
    xml.push_str("</lyrics></song>\n");
    ensure!(xml.len() <= LIMIT, "OpenLyrics export exceeds 8 MiB");
    Ok(xml.into_bytes())
}
