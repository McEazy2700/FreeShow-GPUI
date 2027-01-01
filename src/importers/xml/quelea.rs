use super::*;
use async_zip::base::read::seek::ZipFileReader;
use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
use std::{collections::HashSet, fs::File};

pub(super) fn recognizes(root: Source<'_, '_>) -> bool {
    root.has_tag_name("song")
        && child(root, "lyrics").is_some_and(|n| child(n, "section").is_some())
}

// Quelea puts a row of annotation labels above the corresponding text.
// Require an actual following row. Do not lose dangling labels or interpret
// arbitrary bracketed phrases as annotations.
fn annotation(line: &str) -> bool {
    line.split_whitespace().all(|word| {
        let Some(rest) = word.strip_prefix(['A', 'B', 'C', 'D', 'E', 'F', 'G']) else {
            return false;
        };
        let rest = rest.strip_prefix(['#', 'b']).unwrap_or(rest);
        let rest = rest.strip_prefix('m').unwrap_or(rest);
        matches!(rest, "" | "13")
            || rest
                .strip_prefix(|c: char| c.is_ascii_digit())
                .is_some_and(|suffix| matches!(suffix, "" | "7" | "9" | "13"))
    })
}

#[derive(Default)]
struct Budget {
    bytes: usize,
    rows: usize,
    labels: usize,
}
impl Budget {
    fn item(&mut self, src: &str, language: Option<&str>) -> Result<V> {
        self.bytes += src.len();
        ensure!(self.bytes <= 1024 * 1024, "Quelea text exceeds 1 MiB");
        let mut lines = src.lines().filter(|s| !s.trim().is_empty()).peekable();
        let mut rows = vec![];
        let mut annotations = vec![];
        while let Some(mut text) = lines.next() {
            self.rows += 1;
            ensure!(
                self.rows <= 8192 && text.len() <= 32768,
                "Excessive Quelea text"
            );
            if annotation(text) && lines.peek().is_some_and(|next| !annotation(next)) {
                let mut pos = 0;
                let mut marks = vec![];
                for part in text.split_inclusive(char::is_whitespace) {
                    let key = part.trim();
                    if !key.is_empty() {
                        self.labels += 1;
                        ensure!(
                            self.labels <= 8192 && marks.len() < 256,
                            "Too many annotations"
                        );
                        marks.push(json!({"id":id(),"key":key,"pos":pos}));
                    }
                    pos += part.encode_utf16().count();
                }
                annotations.push((rows.len(), marks));
                text = lines.next().unwrap();
                ensure!(text.len() <= 32768, "Excessive Quelea text");
            }
            rows.push(text);
        }
        let mut item = crate::show::make_item(&rows.join("\n"));
        item["gpuiLiteral"] = json!(true);
        if let Some(lang) = language {
            item["language"] = json!(lang);
        }
        for (i, marks) in annotations {
            item["lines"][i]["chords"] = V::Array(marks);
        }
        Ok(item)
    }
}

pub(super) fn convert(root: Source<'_, '_>) -> Result<Show> {
    let lyrics = child(root, "lyrics").context("Missing Quelea lyrics")?;
    let sections = lyrics.children().filter(|n| n.has_tag_name("section"));
    let count = sections.clone().count();
    ensure!(
        (1..=1024).contains(&count),
        "Expected 1–1,024 Quelea sections"
    );
    let mut translations = vec![];
    let mut bytes = 0;
    for node in root.children().filter(|n| n.has_tag_name("translation")) {
        let language = field(node, "name");
        ensure!(
            translations.len() < 8 && language.len() <= 128,
            "Too many translations or long language label"
        );
        let value = raw_field(node, "tlyrics").replace("\r\n", "\n");
        bytes += value.len();
        ensure!(bytes <= 1024 * 1024, "Quelea translations exceed 1 MiB");
        translations.push((language, value));
    }
    // Do not trim tlyrics before splitting. Empty initial blocks reserve
    // positions for sections which have no translation.
    let mut blocks = translations
        .iter()
        .map(|(language, value)| (language, value.split("\n\n")))
        .collect::<Vec<_>>();
    let title = field(root, "title");
    let notes = field(root, "notes");
    ensure!(
        title.len() <= 4096 && notes.len() <= 65536,
        "Excessive Quelea metadata"
    );
    let mut show = Show::new(if title.is_empty() { "Untitled" } else { &title }, &[]);
    show.order().clear();
    show.data["slides"] = json!({});
    show.data["origin"] = json!("quelea");
    show.data["meta"] = metadata(
        root,
        &[
            ("title", "title"),
            ("author", "author"),
            ("copyright", "copyright"),
            ("ccli", "CCLI"),
            ("capo", "capo"),
            ("key", "key"),
            ("publisher", "publisher"),
            ("year", "year"),
            ("sequence", "sequence"),
        ],
    )?;
    if let Some(number) = show.data["meta"]["CCLI"].as_str().map(str::to_owned) {
        show.data["quickAccess"]["CCLI"] = json!(number);
    }
    let layout = show.layout().to_owned();
    show.data["layouts"][layout]["notes"] = json!(notes);
    let mut budget = Budget::default();
    for section in sections {
        let raw = section.attribute("title").unwrap_or("").trim();
        ensure!(raw.len() <= 128, "Quelea section title is too long");
        let name = crate::text::group_name(heading(raw).as_deref().unwrap_or(raw));
        let mut items = vec![];
        for (language, lines) in &mut blocks {
            if let Some(part) = lines.next().filter(|s| !s.trim().is_empty()) {
                items.push(budget.item(part, Some(language))?);
            }
        }
        let text = raw_field(section, "lyrics");
        if !text.trim().is_empty() {
            items.push(budget.item(&text, None)?);
        }
        if items.is_empty() {
            continue;
        }
        // Native GPUI shows all language layers. Give each one its own band
        // instead of placing every translation over the original.
        if items.len() > 1 {
            let height = 904 / items.len();
            for (i, item) in items.iter_mut().enumerate() {
                item["style"] = json!(format!(
                    "top:{}px;left:50px;height:{height}px;width:1820px;",
                    88 + i * height
                ));
            }
        }
        show.append(&name, "");
        let key = string(&show.order().last().unwrap()["id"]).to_owned();
        show.data["slides"][key]["items"] = V::Array(items);
    }
    ensure!(!show.order().is_empty(), "No Quelea text sections");
    ensure!(
        blocks
            .iter_mut()
            .all(|(_, rest)| rest.all(|part| part.trim().is_empty())),
        "More Quelea translation blocks than sections"
    );
    show.compile()?;
    Ok(show)
}

// QSP is a ZIP of individual XML records. Never use member names as paths,
// even temporarily. Pick out XML and extensionless entries only.
pub(super) async fn archive(
    path: &Path,
    deadline: Instant,
    accept: &mut Visitor<'_>,
) -> Result<()> {
    const MAX_PACK: u64 = 256 * 1024 * 1024;
    ensure!(
        store::regular(path)?.len() <= MAX_PACK,
        "Quelea package exceeds 256 MiB"
    );
    let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(File::open(path)?))).await?;
    let count = zip.file().entries().len();
    ensure!(count <= 8192, "Too many Quelea ZIP entries");
    let mut names = HashSet::new();
    let mut bytes = 0;
    let mut found = 0;
    for i in 0..count {
        ensure!(Instant::now() < deadline, "Quelea import timed out");
        let entry = &zip.file().entries()[i];
        let name = portable::safe_member(entry.filename().as_str()?)?;
        let base = name.rsplit('/').next().unwrap_or_default();
        if base.is_empty() || (base.contains('.') && !base.ends_with(".xml")) {
            continue;
        }
        ensure!(names.insert(name), "Duplicate Quelea ZIP entry");
        let size = entry.uncompressed_size();
        let crc = entry.crc32();
        ensure!(size <= 8 * 1024 * 1024, "Quelea XML member exceeds 8 MiB");
        bytes += size;
        ensure!(bytes <= MAX_PACK, "Quelea package expands above 256 MiB");
        let mut reader = zip.reader_without_entry(i).await?;
        let mut raw = vec![];
        (&mut reader).take(size + 1).read_to_end(&mut raw).await?;
        ensure!(
            raw.len() as u64 == size && reader.compute_hash() == crc,
            "Damaged Quelea ZIP data"
        );
        let raw = std::str::from_utf8(&raw)?.trim_start_matches('\u{feff}');
        let doc = parse(raw)?;
        let root = doc.root_element();
        if !root.has_tag_name("song") {
            continue;
        }
        found += 1;
        accept("Quelea", convert(root))?;
    }
    ensure!(found > 0, EMPTY);
    Ok(())
}
