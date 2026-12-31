//! Import text and XML song libraries without starting an external converter.
use crate::show::Show;
use anyhow::{Context, Result, ensure};
use serde_json::json;

fn group_name(code: &str) -> String {
    let code = code.trim().trim_start_matches('[').trim_end_matches(']');
    let Some(first) = code.chars().next() else {
        return "Verse".into();
    };
    let (key, number) = code.split_at(first.len_utf8());
    if !number.chars().all(|c| c.is_ascii_digit()) {
        return code.into();
    }
    let full = match key.to_ascii_lowercase().as_str() {
        "v" => "Verse",
        "c" => "Chorus",
        "b" => "Bridge",
        "p" => "Pre Chorus",
        "t" => "Tag",
        "e" => "Outro",
        "i" => "Intro",
        _ => return code.into(),
    };
    format!("{full} {number}").trim().to_owned()
}
pub fn text_show(name: &str, content: &str, opensong: bool) -> Result<Show> {
    let mut blocks = vec![];
    let mut group = "Verse".to_owned();
    let mut lines = vec![];
    for raw in content.trim_start_matches('\u{feff}').lines().chain([""]) {
        let line = raw.trim();
        let header = line.starts_with('[') && line.ends_with(']');
        if header || line.is_empty() {
            if !lines.is_empty() {
                blocks.push((group.clone(), lines.join("\n")));
                lines.clear();
            }
            if header {
                group = group_name(line);
            }
        } else if !(opensong && (line.starts_with(['.', ';']) || line == "---")) {
            lines.push(line);
        }
    }
    from_blocks(name, &blocks)
}
fn from_blocks(name: &str, blocks: &[(String, String)]) -> Result<Show> {
    ensure!(
        !blocks.is_empty() && blocks.len() <= 20000,
        "Expected 1 to 20,000 slides"
    );
    let refs = blocks
        .iter()
        .map(|(g, t)| (g.as_str(), t.as_str()))
        .collect::<Vec<_>>();
    Ok(Show::new(name, &refs))
}
pub fn xml_show(name: &str, content: &str) -> Result<Show> {
    let doc = roxmltree::Document::parse(content)?;
    let root = doc.root_element();
    ensure!(
        root.tag_name().name() == "song",
        "Expected OpenLyrics or OpenSong XML"
    );
    let first = |key: &str| {
        root.descendants()
            .find(|e| e.is_element() && e.tag_name().name() == key)
            .and_then(|n| n.text())
    };
    let title = first("title").unwrap_or(name);
    let lyrics = root
        .descendants()
        .find(|n| n.has_tag_name("lyrics"))
        .context("Missing lyrics")?;
    let mut s = if lyrics.children().any(|n| n.has_tag_name("verse")) {
        let mut blocks = Vec::new();
        for verse in lyrics.children().filter(|n| n.has_tag_name("verse")) {
            let group = group_name(verse.attribute("name").unwrap_or("v"));
            for line in verse.children().filter(|n| n.has_tag_name("lines")) {
                let mut value = String::new();
                for n in line.descendants() {
                    if n.has_tag_name("br") {
                        value.push('\n');
                    }
                    if n.is_text() {
                        value.push_str(n.text().unwrap_or_default());
                    }
                }
                blocks.push((group.clone(), value.trim().to_string()));
            }
        }
        from_blocks(title, &blocks)?
    } else {
        text_show(title, lyrics.text().unwrap_or(""), true)?
    };
    s.data["meta"]["author"] = json!(first("author").unwrap_or(""));
    s.data["meta"]["copyright"] = json!(first("copyright").unwrap_or(""));
    if let Some(order) = first("verseOrder").or_else(|| first("presentation")) {
        let mut layout = vec![];
        for code in order.split_whitespace() {
            let name = group_name(code);
            let mut found = false;
            for c in s
                .cues
                .iter()
                .filter(|c| c.group.eq_ignore_ascii_case(&name))
            {
                ensure!(layout.len() < 20000, "Too many slide references");
                found = true;
                layout.push(json!({"id":c.id}));
            }
            if !found {
                return Ok(s);
            }
        }
        if !layout.is_empty() {
            *s.order() = layout;
            s.compile()?;
        }
    }
    Ok(s)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_openlyrics() {
        let data = r#"<song xmlns="http://openlyrics.info/namespace/2009/song"><properties><title>Service</title><verseOrder>v1 c v1</verseOrder></properties><lyrics><verse name="v1"><lines>One<br/>Two</lines></verse><verse name="c"><lines>Three</lines></verse></lyrics></song>"#;
        let s = xml_show("file", data).unwrap();
        assert_eq!(s.cues.len(), 3);
        assert_eq!(s.cues[0].id, s.cues[2].id);
        assert_eq!(s.cues[0].text, "One\nTwo");
    }
    #[test]
    fn groups_import_with_windows_newlines() {
        let s = text_show("Example", "[V1]\r\nHere\r\n\r\nThere\r\n[C]\r\nEnd", true).unwrap();
        assert_eq!(s.cues[2].group, "Chorus");
        assert_eq!(s.cues[1].group, "Verse 1");
    }
}
