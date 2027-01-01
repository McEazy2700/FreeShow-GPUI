//! Import text and XML song libraries without starting an external converter.
use crate::show::{Show, ext, id};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{collections::HashMap, io::Read, path::Path};

#[path = "pdf/mod.rs"]
mod pdf;
pub(crate) use pdf::preflight_thumbnail;
#[path = "pptx/mod.rs"]
mod pptx;
pub(crate) use pptx::export::write as export_powerpoint;
#[path = "importers/song.rs"]
pub(crate) mod song_import;

pub(crate) fn group_name(code: &str) -> String {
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
        "e" | "o" => "Outro",
        "i" => "Intro",
        _ => return code.into(),
    };
    format!("{full} {number}").trim().to_owned()
}

/// Read a bounded local document, including older BOM-prefixed Windows files.
pub fn read(path: &Path, limit_mb: u64) -> Result<String> {
    let limit = limit_mb * 1024 * 1024;
    let mut bytes = vec![];
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Select a regular file");
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Document exceeds {limit_mb} MiB"
    );
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        ensure!(bytes.len() % 2 == 0, "Truncated UTF-16 document");
        let pair = if bytes[0] == 255 {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let units = bytes[2..]
            .chunks_exact(2)
            .map(|p| pair([p[0], p[1]]))
            .collect::<Vec<_>>();
        return Ok(String::from_utf16(&units)?);
    }
    let mut raw = String::from_utf8(bytes)?;
    if raw.starts_with('\u{feff}') {
        raw.drain(..3);
    }
    Ok(raw)
}

pub fn load(path: &Path) -> Result<Show> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    match ext(path).as_str() {
        _ if crate::video::video(path) => {
            crate::project::media_show(&serde_json::json!({"type":"video","id":path}))
        }
        "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg" => {
            crate::project::media_show(&serde_json::json!({"type":"audio","id":path}))
        }
        "sng" => crate::catalog::importers::songbeamer::read(path),
        "ssc" | "qsp" => crate::catalog::importers::single(path),
        "pdf" => pdf::read(path),
        "pptx" | "ppsx" => pptx::read(path),
        "show" => Show::parse(&read(path, 64)?),
        "csv" => crate::table::delimited(&name, &read(path, 4)?, ','),
        "tsv" => crate::table::delimited(&name, &read(path, 4)?, '\t'),
        "txt" => text_show(&name, &read(path, 4)?, false),
        "" | "xml" | "opensong" | "openlyrics" => xml_show(&name, &read(path, 8)?),
        "pro4" | "pro5" | "pro6" => crate::formats::xml(path),
        "pro" => match crate::formats::pro(path)? {
            Some(s) => Ok(s),
            None => chordpro(&name, &read(path, 4)?),
        },
        "cho" | "chordpro" | "chopro" | "crd" | "chord" | "onsong" => {
            chordpro(&name, &read(path, 4)?)
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" => Show::load(path),
        _ => anyhow::bail!(
            "Choose a FreeShow, ProPresenter, PDF, PowerPoint, CSV, text, OpenSong, OpenLyrics, ChordPro or media file"
        ),
    }
}

#[derive(Default)]
struct Line {
    text: String,
    chords: Vec<V>,
}
impl Line {
    fn chord(&mut self, pos: usize, key: &str) {
        if !key.trim().is_empty() {
            self.chords
                .push(json!({"id":id(),"pos":pos,"key":key.trim()}));
        }
    }
}
#[derive(Default)]
struct Page {
    lines: Vec<Line>,
    notes: Vec<String>,
}
struct Group {
    name: String,
    pages: Vec<Page>,
}
#[derive(Default)]
struct Song {
    groups: Vec<Group>,
    indices: HashMap<String, usize>,
    pending: Page,
    page_count: usize,
    line_count: usize,
}
impl Song {
    fn finish(&mut self, code: &str, grouped: bool) -> Result<()> {
        if self.pending.lines.is_empty() {
            return Ok(());
        }
        self.page_count += 1;
        self.line_count += self.pending.lines.len();
        ensure!(
            self.page_count <= 20000 && self.line_count <= 100000,
            "Too many slides or lines"
        );
        ensure!(code.len() <= 256, "Section name too long");
        let name = group_name(code);
        let i = if grouped {
            *self
                .indices
                .entry(name.to_lowercase())
                .or_insert(self.groups.len())
        } else {
            self.groups.len()
        };
        if i == self.groups.len() {
            self.groups.push(Group {
                name,
                pages: vec![],
            });
        }
        self.groups[i].pages.push(std::mem::take(&mut self.pending));
        Ok(())
    }
    fn build(self, name: &str, order: &str) -> Result<Show> {
        ensure!(self.page_count > 0, "No slides found");
        let mut show = Show::new(name, &[]);
        show.data["slides"] = json!({});
        show.order().clear();
        for group in &self.groups {
            let mut ids = Vec::new();
            for page in &group.pages {
                let body = page
                    .lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                show.append(&group.name, &body);
                let key = show.order().last().unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let slide = &mut show.data["slides"][&key];
                slide["notes"] = json!(page.notes.join("\n"));
                for (j, line) in page.lines.iter().enumerate() {
                    if !line.chords.is_empty() {
                        slide["items"][0]["lines"][j]["chords"] = json!(line.chords);
                    }
                }
                if !ids.is_empty() {
                    slide["group"] = V::Null;
                    show.order().pop();
                }
                ids.push(key);
            }
            if ids.len() > 1 {
                show.data["slides"][&ids[0]]["children"] = json!(&ids[1..]);
            }
        }
        let mut arranged = vec![];
        for code in order.split_whitespace() {
            let key = group_name(code).to_lowercase();
            let Some(&i) = self.indices.get(&key) else {
                // A stale presentation must not silently drop the other verses.
                arranged.clear();
                break;
            };
            ensure!(arranged.len() < 20000, "Too many sections in presentation");
            arranged.push(show.order()[i].clone());
        }
        if !arranged.is_empty() {
            *show.order() = arranged;
        }
        show.compile()?;
        Ok(show)
    }
}

fn parse_text(content: &str, opensong: bool) -> Result<Song> {
    let mut song = Song::default();
    let mut group = "Verse";
    let mut line = Line::default();
    for raw in content.trim_start_matches('\u{feff}').lines() {
        let mut part = raw.trim();
        if let Some((code, rest)) = part.strip_prefix('[').and_then(|s| s.split_once(']'))
            && (opensong || rest.trim().is_empty())
        {
            song.finish(group, opensong)?;
            group = code;
            part = rest.trim();
            if part.is_empty() {
                continue;
            }
        }
        if opensong {
            if let Some(note) = part.strip_prefix(';') {
                song.pending.notes.push(note.trim().into());
                continue;
            }
            if let Some(keys) = part.strip_prefix('.') {
                let mut pos = 0;
                for token in keys.split_inclusive(char::is_whitespace) {
                    line.chord(pos, token);
                    pos += token.encode_utf16().count();
                }
                continue;
            }
        }
        if part.is_empty() || opensong && part == "---" {
            song.finish(group, opensong)?;
            continue;
        }
        if opensong {
            for (index, page) in part.split("||").enumerate() {
                if index > 0 {
                    song.finish(group, true)?;
                }
                for value in page.split('|').filter(|s| !s.trim().is_empty()) {
                    line.text = value.replace('_', "").trim().into();
                    song.pending.lines.push(std::mem::take(&mut line));
                }
            }
        } else {
            song.pending.lines.push(Line {
                text: part.into(),
                ..Default::default()
            });
        }
    }
    song.finish(group, opensong)?;
    Ok(song)
}

pub fn text_show(name: &str, content: &str, opensong: bool) -> Result<Show> {
    parse_text(content, opensong)?.build(name, "")
}

// Chord positions use UTF-16 code units, matching the original application's
// string indices, including when a lyric contains a non-BMP character.
fn inline_chords(raw: &str) -> Line {
    let (text, marks) = crate::chords::parse_line(raw);
    let mut line = Line {
        text,
        ..Default::default()
    };
    for mark in marks {
        line.chord(mark.pos, &mark.key);
    }
    line
}

fn chordpro(name: &str, source: &str) -> Result<Show> {
    ensure!(!source.contains('\0'), "Expected a text ChordPro file");
    let mut song = Song::default();
    let mut meta = json!({});
    let mut section = "Verse".to_owned();
    let mut repeats = vec![];
    let mut chorus = None;
    let mut in_chorus_end = None;
    let mut notes = vec![];
    for raw in source.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() {
            song.finish(&section, false)?;
            continue;
        }
        if let Some(directive) = line.strip_prefix('{').and_then(|d| d.strip_suffix('}')) {
            let (command, value) = directive.split_once(':').unwrap_or((directive, ""));
            let value = value.trim();
            let command = command.to_ascii_lowercase();
            let key = match command.trim() {
                "t" | "title" => "title",
                "su" | "subtitle" => "publisher",
                "k" | "key" => "key",
                "ccli" | "d_ccli" => "CCLI",
                "f" | "copyright" => "copyright",
                "lyricist" | "author" => "author",
                k @ ("artist" | "composer" | "number" | "year" | "tempo" | "capo") => k,
                "notes" => {
                    notes.push(value);
                    continue;
                }
                "c" | "comment" | "ci" | "comment_italic" | "cb" | "comment_box" => {
                    song.pending.notes.push(value.into());
                    continue;
                }
                "new_page" | "np" | "column_break" | "colb" => {
                    song.finish(&section, false)?;
                    continue;
                }
                "chorus" => {
                    song.finish(&section, false)?;
                    let first = chorus.context("No chorus defined")?;
                    let end = in_chorus_end.unwrap_or(song.groups.len());
                    ensure!(end > first, "Empty chorus");
                    repeats.push((song.groups.len(), first..end));
                    continue;
                }
                k if k.starts_with("start_of_") || matches!(k, "soc" | "sov" | "sob") => {
                    song.finish(&section, false)?;
                    section = if !value.is_empty() {
                        value.into()
                    } else {
                        match k {
                            "soc" | "start_of_chorus" => "Chorus".into(),
                            "sov" | "start_of_verse" => "Verse".into(),
                            "sob" | "start_of_bridge" => "Bridge".into(),
                            _ => k.trim_start_matches("start_of_").replace('_', " "),
                        }
                    };
                    if matches!(k, "soc" | "start_of_chorus") {
                        chorus = Some(song.groups.len());
                        in_chorus_end = None;
                    }
                    continue;
                }
                k if k.starts_with("end_of_") || matches!(k, "eoc" | "eov" | "eob") => {
                    song.finish(&section, false)?;
                    section = "Verse".into();
                    if matches!(k, "eoc" | "end_of_chorus") {
                        in_chorus_end = Some(song.groups.len());
                    }
                    continue;
                }
                _ => continue,
            };
            meta[key] = json!(value);
        } else {
            song.pending.lines.push(inline_chords(raw));
        }
    }
    song.finish(&section, false)?;
    let mut s = song.build(meta["title"].as_str().unwrap_or(name), "")?;
    if !repeats.is_empty() {
        let layout = s.order();
        let mut sequence = vec![];
        let mut cursor = 0;
        for (after, range) in repeats {
            ensure!(
                range.start < range.end && range.end <= layout.len(),
                "Invalid chorus"
            );
            ensure!(
                sequence.len() + range.len() + after - cursor <= 20000,
                "Too many repeated sections"
            );
            sequence.extend_from_slice(&layout[cursor..after]);
            sequence.extend_from_slice(&layout[range]);
            cursor = after;
        }
        sequence.extend_from_slice(&layout[cursor..]);
        *layout = sequence;
        s.compile()?;
    }
    s.data["origin"] = json!("chordpro");
    s.data["meta"] = meta;
    let layout = s.layout().to_owned();
    s.data["layouts"][layout]["notes"] = json!(notes.join("\n"));
    Ok(s)
}

fn read_lyrics(
    node: roxmltree::Node<'_, '_>,
    page: &mut Page,
    current: &mut Line,
    pos: &mut usize,
    depth: usize,
) -> Result<()> {
    ensure!(depth < 32, "Lyrics are nested too deeply");
    for child in node.children() {
        if child.is_text() {
            let value = child.text().unwrap_or("");
            let value = if value.contains(['\n', '\r']) {
                value.trim()
            } else {
                value
            };
            *pos += value.encode_utf16().count();
            current.text.push_str(value);
        } else if child.is_element() {
            match child.tag_name().name() {
                "br" => {
                    page.lines.push(std::mem::take(current));
                    *pos = 0;
                }
                "comment" => page.notes.push(child.text().unwrap_or("").trim().into()),
                "chord" => {
                    let mut key = child
                        .attribute("name")
                        .or(child.attribute("root"))
                        .unwrap_or("")
                        .to_owned();
                    if child.attribute("name").is_none() {
                        let suffix = match child.attribute("structure").unwrap_or("") {
                            "min" => "m",
                            "maj" => "",
                            "min7" => "m7",
                            v => v,
                        };
                        key.push_str(suffix);
                        if let Some(bass) = child.attribute("bass") {
                            key.push('/');
                            key.push_str(bass);
                        }
                    }
                    current.chord(*pos, &key);
                    read_lyrics(child, page, current, pos, depth + 1)?;
                }
                _ => read_lyrics(child, page, current, pos, depth + 1)?,
            }
        }
    }
    Ok(())
}

pub fn xml_show(name: &str, content: &str) -> Result<Show> {
    let doc = roxmltree::Document::parse_with_options(
        content,
        roxmltree::ParsingOptions {
            nodes_limit: 300_000,
            ..Default::default()
        },
    )?;
    let root = doc.root_element();
    if let Some(show) = crate::catalog::importers::single_xml(root, name)? {
        return Ok(show);
    }
    ensure!(
        root.has_tag_name("song"),
        "Expected OpenLyrics or OpenSong XML"
    );
    let first = |key: &str| {
        root.descendants()
            .find(|n| n.has_tag_name(key))
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let title = first("title").unwrap_or(name);
    let lyrics = root
        .descendants()
        .find(|n| n.has_tag_name("lyrics"))
        .context("Missing lyrics")?;
    let structured = lyrics.children().any(|n| n.has_tag_name("verse"));
    let song = if structured {
        let mut song = Song::default();
        for verse in lyrics.children().filter(|n| n.has_tag_name("verse")) {
            let label = format!(
                "{}{}",
                verse.attribute("type").unwrap_or("v"),
                verse.attribute("label").unwrap_or("")
            );
            let code = verse.attribute("name").unwrap_or(&label);
            if !verse.children().any(|n| n.has_tag_name("lines")) {
                // Older OpenLP songs embed each verse in CDATA.
                for line in verse.text().unwrap_or("").lines().map(str::trim) {
                    if line.is_empty() || line == "[---]" {
                        song.finish(code, true)?;
                    } else {
                        song.pending.lines.push(inline_chords(line));
                    }
                }
            }
            for lines in verse.children().filter(|n| n.has_tag_name("lines")) {
                let mut current = Line::default();
                let mut pos = 0;
                read_lyrics(lines, &mut song.pending, &mut current, &mut pos, 0)?;
                if !current.text.is_empty() || !current.chords.is_empty() {
                    song.pending.lines.push(current);
                }
                song.finish(code, true)?;
            }
            song.finish(code, true)?;
        }
        song
    } else {
        parse_text(lyrics.text().unwrap_or(""), true)?
    };
    let order = first("verseOrder")
        .or_else(|| first("presentation"))
        .unwrap_or("");
    let mut s = song.build(title, order)?;
    s.data["origin"] = json!(if structured { "openlp" } else { "opensong" });
    let mut authors = vec![];
    let mut artists = vec![];
    for a in root.descendants().filter(|n| n.has_tag_name("author")) {
        if let Some(author) = a.text().map(str::trim).filter(|s| !s.is_empty()) {
            if a.attribute("type") == Some("music") {
                artists.push(author);
            } else {
                authors.push(author);
            }
        }
    }
    let number = first("hymn_number").or_else(|| {
        root.descendants()
            .find(|n| n.has_tag_name("songbook"))
            .and_then(|n| n.attribute("entry"))
    });
    s.data["meta"] = json!({"title":title,"author":authors.join(", "),"artist":artists.join(", "),
        "copyright":first("copyright").unwrap_or(""),"key":first("key").unwrap_or(""),
        "number":number.unwrap_or(""),"CCLI":first("ccliNo").or_else(||first("ccli")).unwrap_or("")});
    if let Some(number) = number {
        s.data["quickAccess"] = json!({"number":number});
    }
    if let Some(notes) = first("aka").or_else(|| first("comments")) {
        let layout = s.layout().to_owned();
        s.data["layouts"][layout]["notes"] = json!(notes);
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
    #[test]
    fn opensong_preserves_notes_metadata_chords_and_repeated_children() {
        let xml = r#"<song><title>Assembly</title><author>Example</author>
        <presentation>C V1 C</presentation><aka>Welcome</aka><ccli>321</ccli>
        <hymn_number>42</hymn_number><key>G</key><lyrics><![CDATA[
        [V1]
        Check the light|Check the desk
        [C]
        ; Back to the start
        .G    Am
         Open_this||Now
        [c]
         Exit
        ]]></lyrics></song>"#;
        let s = xml_show("file", xml).unwrap();
        assert_eq!(s.name(), "Assembly");
        assert_eq!(s.data["meta"]["CCLI"], "321");
        assert_eq!(s.data["quickAccess"]["number"], "42");
        assert_eq!(s.data["layouts"][s.layout()]["notes"], "Welcome");
        assert_eq!(s.cues.len(), 7);
        assert_eq!(s.cues[0].text, "Openthis");
        assert_eq!(s.cues[0].notes, "Back to the start");
        assert_eq!(s.cues[0].id, s.cues[4].id);
        assert_eq!(s.cues[1].id, s.cues[5].id);
        assert!(s.cues[1].child);
        assert_eq!(s.cues[2].text, "Exit");
        assert_eq!(s.cues[3].text, "Check the light\nCheck the desk");
        let chords = &s.data["slides"][&s.cues[0].id]["items"][0]["lines"][0]["chords"];
        assert_eq!(chords[1]["key"], "Am");
        assert_eq!(chords[1]["pos"], 5);
        let restored = Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap()).unwrap();
        assert_eq!(restored.data, s.data);
    }
    #[test]
    fn openlyrics_mixed_content_and_typed_contributors() {
        let xml = r#"<song xmlns="http://openlyrics.info/namespace/2009/song">
        <properties><titles><title>Town Hall</title></titles>
        <authors><author type="words">Kai</author><author>Mel</author><author type="music">Ali</author></authors>
        <songbooks><songbook entry="100" name="Book"/></songbooks><ccliNo>007</ccliNo></properties>
        <lyrics><verse name="v1">
            <lines>🌊<chord root="A" structure="min" bass="G">One</chord><br/>Two <tag name="bold">three</tag><comment>Private</comment></lines>
            <lines>Next</lines>
        </verse></lyrics></song>"#;
        let s = xml_show("file", xml).unwrap();
        assert_eq!(s.name(), "Town Hall");
        assert_eq!(s.data["meta"]["author"], "Kai, Mel");
        assert_eq!(s.data["meta"]["artist"], "Ali");
        assert_eq!(s.data["meta"]["CCLI"], "007");
        assert_eq!(s.data["meta"]["number"], "100");
        assert_eq!(s.cues[0].text, "🌊One\nTwo three");
        assert_eq!(s.cues[0].notes, "Private");
        let chord = &s.data["slides"][&s.cues[0].id]["items"][0]["lines"][0]["chords"][0];
        assert_eq!(chord["key"], "Am/G");
        assert_eq!(chord["pos"], 2);
        assert!(s.cues[1].child);
    }
    #[test]
    fn chordpro_references_whole_chorus_without_displaying_directives() {
        let source = "{t: Sound check}\n{k: D}\n{c: Private}\n[D]One 🌈[G]two\n{soc}\nRed\n\nBlue\n{eoc}\nAgain\n{chorus}\n";
        let s = chordpro("fixture", source).unwrap();
        assert_eq!(s.name(), "Sound check");
        assert_eq!(s.data["meta"]["key"], "D");
        assert_eq!(s.cues[0].notes, "Private");
        assert_eq!(s.cues[0].text, "One 🌈two");
        assert_eq!(s.cues[1].id, s.cues[4].id);
        assert_eq!(s.cues[2].id, s.cues[5].id);
        assert_eq!(
            s.data["slides"][&s.cues[0].id]["items"][0]["lines"][0]["chords"][1]["pos"],
            6
        );
        assert!(chordpro("bad", "{chorus}").is_err());
        assert!(chordpro("bad", "binary\0file").is_err());
    }
    #[test]
    fn utf16_extensionless_and_openlp_cdata_import() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service");
        let xml = "<song><title>講演</title><lyrics><verse type=\"b\" label=\"1\"><![CDATA[Check\r\n[---]\r\nNext]]></verse></lyrics></song>";
        let raw = std::iter::once(0xfeff)
            .chain(xml.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        std::fs::write(&path, &raw).unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.name(), "講演");
        assert_eq!(s.cues[0].group, "Bridge 1");
        assert_eq!(s.cues[1].text, "Next");
        std::fs::write(&path, &raw[0..raw.len() - 1]).unwrap();
        assert!(load(&path).is_err());
    }
    #[test]
    fn rejects_invalid_xml_and_empty_text() {
        assert!(xml_show("bad", "<song><lyrics>").is_err());
        assert!(xml_show("bad", "<song><lyrics>  </lyrics></song>").is_err());
        assert!(text_show("bad", "[Verse]\n\n", true).is_err());
        assert!(text_show("bad", &"slide\n\n".repeat(20001), false).is_err());
    }
}
