//! Parse selected text fields only. No themes, paths, IDs, scripts, actions
//! or external references are passed to a presentation.
mod quelea;
use super::*;
use roxmltree::{Document, Node, ParsingOptions};

type Source<'a, 'd> = Node<'a, 'd>;
type Visitor<'a> = dyn FnMut(&str, Result<Show>) -> Result<()> + 'a;
const MANY: &str = "Multiple entries • use Show library → Import songbooks to review all records";
const EMPTY: &str = "No supported text records in this songbook";
const MAX_XML_MB: u64 = 32;

fn parse(raw: &str) -> Result<Document<'_>> {
    ensure!(raw.len() <= 48 * 1024 * 1024, "Decoded XML exceeds 48 MiB");
    Ok(Document::parse_with_options(
        raw,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 600_000,
            ..Default::default()
        },
    )?)
}

pub(super) fn import(out: &mut Sink, path: &Path) -> Result<()> {
    let deadline = out.deadline;
    read(path, deadline, &mut |category, record| {
        out.push(category, record)
    })
}
fn read(path: &Path, deadline: Instant, accept: &mut Visitor<'_>) -> Result<()> {
    if ext(path) == "qsp" {
        return futures::executor::block_on(quelea::archive(path, deadline, accept));
    }
    let raw = crate::text::read(path, MAX_XML_MB)?;
    let doc = parse(&raw)?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    ensure!(
        visit(doc.root_element(), &name, accept)?,
        "Expected EasySlides, Quelea, MediaShout 5 or VerseVIEW XML • use Import shows for OpenSong and OpenLyrics"
    );
    Ok(())
}

// Never implicitly choose the first record when opening a multi-song source
// as an individual show. The catalog importer can review even skipped entries.
#[derive(Default)]
struct Single(Option<Result<Show>>);
impl Single {
    fn add(&mut self, record: Result<Show>) -> Result<()> {
        ensure!(self.0.is_none(), MANY);
        self.0 = Some(record);
        Ok(())
    }
}
pub(crate) fn single(path: &Path) -> Result<Show> {
    let mut out = Single::default();
    read(
        path,
        Instant::now() + Duration::from_secs(15),
        &mut |_, record| out.add(record),
    )?;
    out.0.context(EMPTY)?
}
pub(crate) fn single_xml(root: Source<'_, '_>, name: &str) -> Result<Option<Show>> {
    let mut out = Single::default();
    if !visit(root, name, &mut |_, record| out.add(record))? {
        return Ok(None);
    }
    out.0.context(EMPTY)?.map(Some)
}

fn visit(root: Source<'_, '_>, name: &str, accept: &mut Visitor<'_>) -> Result<bool> {
    let mut count = 0;
    let mut send = |category: &str, record: Result<Show>| {
        count += 1;
        accept(category, record)
    };
    match root.tag_name().name() {
        "Easyslides" | "EasySlides" | "EasiSlides" => {
            for entry in root.children().filter(|n| n.has_tag_name("Item")) {
                send("EasySlides", easy(entry))?;
            }
        }
        "MediaShout5_Document" => {
            for cues in root.children().filter(|n| n.has_tag_name("Cues")) {
                for entry in cues.children().filter(Node::is_element) {
                    send("MediaShout", media(entry, name))?;
                }
            }
        }
        "songDB" => {
            for entry in root.children().filter(|n| n.has_tag_name("song")) {
                let group = field(entry, "category");
                let label = if group.is_empty() {
                    "Uncategorized"
                } else {
                    group.as_str()
                };
                let category = format!("VerseVIEW/{label}");
                if category.len() <= 128 {
                    send(&category, verse(entry))?;
                } else {
                    send(
                        "VerseVIEW",
                        Err(anyhow::anyhow!("VerseVIEW category exceeds 128 bytes")),
                    )?;
                }
            }
        }
        // OpenSong and OpenLyrics also use <song> with a <lyrics> element.
        "song" if quelea::recognizes(root) => send("Quelea", quelea::convert(root))?,
        _ => return Ok(false),
    }
    ensure!(count > 0, EMPTY);
    Ok(true)
}

fn child<'a, 'd>(parent: Source<'a, 'd>, key: &str) -> Option<Source<'a, 'd>> {
    parent.children().find(|n| n.has_tag_name(key))
}
fn field(parent: Source<'_, '_>, key: &str) -> String {
    raw_field(parent, key).trim().to_owned()
}
fn raw_field(parent: Source<'_, '_>, key: &str) -> String {
    let Some(node) = child(parent, key) else {
        return String::new();
    };
    let mut value = String::new();
    for part in node.children() {
        if part.is_text() {
            value.push_str(part.text().unwrap_or_default());
        } else if part.has_tag_name("br") || part.has_tag_name("BR") {
            value.push('\n');
        }
    }
    value
}

fn metadata(node: Source<'_, '_>, fields: &[(&str, &str)]) -> Result<V> {
    let mut meta = json!({});
    for &(key, target) in fields {
        let value = field(node, key);
        ensure!(value.len() <= 4096, "Oversized {key} metadata");
        if !value.is_empty() {
            meta[target] = json!(value);
        }
    }
    Ok(meta)
}

fn finish(words: Words, title: &str, origin: &str, meta: V, notes: &str) -> Result<Show> {
    let mut show = words.finish(title, "", origin, meta, notes)?;
    for cue in &show.cues {
        show.data["slides"][&cue.id]["items"][0]["gpuiLiteral"] = json!(true);
    }
    Ok(show)
}

fn easy(node: Source<'_, '_>) -> Result<Show> {
    let mut words = Words::default();
    let mut meta = metadata(
        node,
        &[
            ("Author", "author"),
            ("Copyright", "copyright"),
            ("SongNumber", "number"),
            ("Folder", "folder"),
            ("CCLI", "CCLI"),
        ],
    )?;
    if string(&meta["number"]).parse::<u64>().unwrap_or_default() == 0 {
        meta.as_object_mut().unwrap().remove("number");
    }
    for line in field(node, "Contents").lines().map(str::trim) {
        if line.is_empty() {
            words.split()?;
            continue;
        }
        let mut rest = line;
        let mut offset = 0;
        for (at, _) in line.match_indices('[') {
            let tail = &line[at + 1..];
            // Limit marker scans so repeated unclosed '[' stays linear.
            let Some(end) = tail
                .as_bytes()
                .iter()
                .take(129)
                .position(|b| *b == b']' || *b == b'[')
            else {
                continue;
            };
            if tail.as_bytes()[end] != b']' {
                continue;
            }
            let token = tail[..end].trim();
            let code = if !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit()) {
                format!("V{token}")
            } else if let Some(code) = heading(&line[at..at + end + 2]) {
                code
            } else if at == 0 && end + 2 == line.len() && !token.is_empty() {
                token.to_owned()
            } else {
                continue;
            };
            let before = line[offset..at].trim();
            if !before.is_empty() {
                words.line(before, false, &[])?;
            }
            words.section(&code, false)?;
            offset = at + end + 2;
            rest = line[offset..].trim();
        }
        if !rest.is_empty() {
            words.line(rest, false, &[])?;
        }
    }
    finish(words, &field(node, "Title1"), "easyslides", meta, "")
}

fn media(node: Source<'_, '_>, fallback: &str) -> Result<Show> {
    let mut words = Words::default();
    let content = child(node, "Content").context("Cue has no text content")?;
    for entry in content.children().filter(|n| n.has_tag_name("Element")) {
        let body = field(entry, "Text");
        if body.is_empty() {
            continue;
        }
        words.section("Verse", false)?;
        for line in body.lines() {
            words.line(line, false, &[])?;
        }
    }
    let meta = metadata(
        node,
        &[
            ("Author", "author"),
            ("Copyright", "copyright"),
            ("CCLI", "CCLI"),
            ("Hymnal", "hymnal"),
        ],
    )?;
    let mut title = field(node, "Title");
    if title.is_empty() {
        title = field(node, "SongTitle");
    }
    finish(
        words,
        if title.is_empty() { fallback } else { &title },
        "mediashout",
        meta,
        "",
    )
}

fn verse(node: Source<'_, '_>) -> Result<Show> {
    let mut words = Words::default();
    for key in ["slide", "slide2"] {
        let raw = field(node, key);
        // Keys are case insensitive in the embedded text. Preserve unknown
        // markup as literal text, never interpret general HTML.
        let mut offset = 0;
        for (at, _) in raw.match_indices('<') {
            let Some(len) = raw.as_bytes()[at..]
                .iter()
                .take(12)
                .position(|b| *b == b'>')
            else {
                continue;
            };
            let tag = raw[at + 1..at + len].trim().trim_end_matches('/').trim();
            let slide = tag.eq_ignore_ascii_case("slide");
            if !slide && !tag.eq_ignore_ascii_case("br") {
                continue;
            }
            for row in raw[offset..at]
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                words.line(row, false, &[])?;
            }
            if slide {
                words.split()?;
            }
            offset = at + len + 1;
        }
        for row in raw[offset..]
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            words.line(row, false, &[])?;
        }
        words.split()?;
    }
    let meta = metadata(
        node,
        &[
            ("author", "author"),
            ("copyright", "copyright"),
            ("publisher", "publisher"),
            ("year", "year"),
            ("subcat", "number"),
            ("category", "category"),
        ],
    )?;
    finish(words, &field(node, "name"), "verseview", meta, "")
}
