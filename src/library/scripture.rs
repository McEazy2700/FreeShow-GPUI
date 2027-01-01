//! Native OpenSong, Zefania, Beblia and OSIS scripture import.
use anyhow::{Context, Result, ensure};
use roxmltree::Node;
use std::path::Path;

// Canonical order for numbered books. Always prefer the edition's own names.
pub(crate) const BOOKS: [(&str, &str); 66] = [
    ("Gen", "Genesis"),
    ("Exod", "Exodus"),
    ("Lev", "Leviticus"),
    ("Num", "Numbers"),
    ("Deut", "Deuteronomy"),
    ("Josh", "Joshua"),
    ("Judg", "Judges"),
    ("Ruth", "Ruth"),
    ("1Sam", "1 Samuel"),
    ("2Sam", "2 Samuel"),
    ("1Kgs", "1 Kings"),
    ("2Kgs", "2 Kings"),
    ("1Chr", "1 Chronicles"),
    ("2Chr", "2 Chronicles"),
    ("Ezra", "Ezra"),
    ("Neh", "Nehemiah"),
    ("Esth", "Esther"),
    ("Job", "Job"),
    ("Ps", "Psalms"),
    ("Prov", "Proverbs"),
    ("Eccl", "Ecclesiastes"),
    ("Song", "Song of Solomon"),
    ("Isa", "Isaiah"),
    ("Jer", "Jeremiah"),
    ("Lam", "Lamentations"),
    ("Ezek", "Ezekiel"),
    ("Dan", "Daniel"),
    ("Hos", "Hosea"),
    ("Joel", "Joel"),
    ("Amos", "Amos"),
    ("Obad", "Obadiah"),
    ("Jonah", "Jonah"),
    ("Mic", "Micah"),
    ("Nah", "Nahum"),
    ("Hab", "Habakkuk"),
    ("Zeph", "Zephaniah"),
    ("Hag", "Haggai"),
    ("Zech", "Zechariah"),
    ("Mal", "Malachi"),
    ("Matt", "Matthew"),
    ("Mark", "Mark"),
    ("Luke", "Luke"),
    ("John", "John"),
    ("Acts", "Acts"),
    ("Rom", "Romans"),
    ("1Cor", "1 Corinthians"),
    ("2Cor", "2 Corinthians"),
    ("Gal", "Galatians"),
    ("Eph", "Ephesians"),
    ("Phil", "Philippians"),
    ("Col", "Colossians"),
    ("1Thess", "1 Thessalonians"),
    ("2Thess", "2 Thessalonians"),
    ("1Tim", "1 Timothy"),
    ("2Tim", "2 Timothy"),
    ("Titus", "Titus"),
    ("Phlm", "Philemon"),
    ("Heb", "Hebrews"),
    ("Jas", "James"),
    ("1Pet", "1 Peter"),
    ("2Pet", "2 Peter"),
    ("1John", "1 John"),
    ("2John", "2 John"),
    ("3John", "3 John"),
    ("Jude", "Jude"),
    ("Rev", "Revelation"),
];
fn attr<'a>(node: Node<'a, '_>, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|&key| node.attribute(key).map(str::trim).filter(|s| !s.is_empty()))
}
fn reference(v: Node<'_, '_>) -> Result<String> {
    let (book, chapter, verse) = if let Some(key) = attr(v, &["osisID", "sID"]) {
        let mut parts = key.split('.');
        let short = parts.next().context("Missing OSIS book")?;
        let chapter = parts.next().context("Missing OSIS chapter")?;
        let verse = parts.next().context("Missing OSIS verse")?;
        let book = v
            .ancestors()
            .find(|a| a.has_tag_name("div") && a.attribute("osisID") == Some(short))
            .and_then(|a| attr(a, &["name"]))
            .or_else(|| {
                BOOKS
                    .iter()
                    .find(|(id, _)| *id == short)
                    .map(|(_, name)| *name)
            })
            .unwrap_or(short);
        (book, chapter, verse)
    } else {
        let ch = v.parent_element().context("Missing chapter")?;
        let book = ch.parent_element().context("Missing book")?;
        let name = attr(book, &["bname", "n", "name", "bsname"])
            .or_else(|| {
                let number = attr(book, &["bnumber", "number"])?.parse::<usize>().ok()?;
                BOOKS.get(number.checked_sub(1)?).map(|(_, name)| *name)
            })
            .context("Missing book name")?;
        (
            name,
            attr(ch, &["cnumber", "n", "number"]).context("Missing chapter number")?,
            attr(v, &["vnumber", "n", "number"]).context("Missing verse number")?,
        )
    };
    ensure!(
        book.len() < 256 && chapter.len() < 32 && verse.len() < 48,
        "Invalid verse reference"
    );
    Ok(format!("{book} {chapter}:{verse}"))
}

#[derive(Default)]
struct Scripture {
    verses: Vec<(String, String)>,
    current: Option<String>,
    milestone: Option<String>,
    body: String,
}
impl Scripture {
    fn finish(&mut self) {
        if let Some(reference) = self.current.take() {
            let text = self.body.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                self.verses.push((reference, text));
            }
        }
        self.body.clear();
        self.milestone = None;
    }
    // OSIS supports both <verse>text</verse> and empty sID / eID markers
    // spanning multiple elements, including paragraphs and poetry.
    fn walk(&mut self, node: Node<'_, '_>, depth: u32) -> Result<()> {
        ensure!(depth <= 64, "Scripture XML nested too deeply");
        if node.is_text() {
            if self.current.is_some() {
                self.body.push_str(node.text().unwrap_or(""));
            }
            return Ok(());
        }
        let tag = node.tag_name().name();
        if matches!(
            tag,
            "note" | "NOTE" | "title" | "REMARK" | "CAPTION" | "xref" | "header"
        ) {
            return Ok(());
        }
        let verse = matches!(tag, "verse" | "v" | "VERS");
        if verse {
            if let Some(end) = node.attribute("eID") {
                ensure!(
                    self.milestone.as_deref() == Some(end),
                    "Mismatched OSIS verse end"
                );
                self.finish();
                return Ok(());
            }
            ensure!(self.current.is_none(), "Overlapping verses");
            ensure!(self.verses.len() < 200000, "Too many verses");
            self.current = Some(reference(node)?);
            self.milestone = node.attribute("sID").map(str::to_owned);
        }
        if self.current.is_some() && matches!(tag, "BR" | "br" | "lb" | "l" | "p") {
            self.body.push(' ');
        }
        for child in node.children() {
            self.walk(child, depth + 1)?;
        }
        if verse && node.attribute("sID").is_none() {
            self.finish();
        }
        Ok(())
    }
}
fn parse(text: &str) -> Result<Vec<(String, String)>> {
    let xml = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 2_000_000,
            ..Default::default()
        },
    )?;
    let mut scripture = Scripture::default();
    scripture.walk(xml.root_element(), 0)?;
    ensure!(scripture.current.is_none(), "Missing OSIS verse end");
    ensure!(
        !scripture.verses.is_empty(),
        "Choose an OpenSong, Zefania, OSIS or Beblia XML Bible"
    );
    Ok(scripture.verses)
}
pub(super) fn bible(path: &Path) -> Result<Vec<(String, String)>> {
    parse(&crate::text::read(path, 64)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editions_omit_footnotes_and_retain_styled_words() {
        let cases = [
            (
                r#"<bible><b n="Psalms"><c n="4"><v n="2">One <i>two</i>.</v></c></b></bible>"#,
                "Psalms 4:2",
            ),
            (
                r#"<XMLBIBLE><BIBLEBOOK bname="Psaumes"><CHAPTER cnumber="4"><VERS vnumber="2">One<BR/><STYLE>two</STYLE><NOTE>footnote</NOTE>.</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>"#,
                "Psaumes 4:2",
            ),
            (
                r#"<bible><testament><book number="19"><chapter number="4"><verse number="2">One two.</verse></chapter></book></testament></bible>"#,
                "Psalms 4:2",
            ),
            (
                r#"<osis xmlns="urn:osis"><div osisID="Ps" name="Salmos"><chapter osisID="Ps.4"><verse osisID="Ps.4.2"><w>One</w> two<note>no</note>.</verse></chapter></div></osis>"#,
                "Salmos 4:2",
            ),
        ];
        for (input, reference) in cases {
            assert_eq!(
                parse(input).unwrap(),
                vec![(reference.to_string(), "One two.".into())]
            );
        }
    }
    #[test]
    fn osis_milestones_span_multiple_lines() {
        let xml = r#"<osis><p><verse sID="a" osisID="1Cor.3.1"/>One</p><p>two.<verse eID="a"/></p><verse osisID="1Cor.3.2">Three</verse></osis>"#;
        assert_eq!(
            parse(xml).unwrap(),
            vec![
                ("1 Corinthians 3:1".into(), "One two.".into()),
                ("1 Corinthians 3:2".into(), "Three".into())
            ]
        );
        assert!(parse(&xml.replace("eID=\"a\"", "eID=\"b\"")).is_err());
    }
}
