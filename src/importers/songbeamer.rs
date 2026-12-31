use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::collections::{BTreeMap, HashMap};

fn decode(bytes: &[u8]) -> String {
    if let Ok(value) = std::str::from_utf8(bytes) {
        value.to_owned()
    } else {
        encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned()
    }
}
fn unpack(value: &str) -> String {
    STANDARD
        .decode(value)
        .map_or_else(|_| value.to_string(), |b| decode(&b))
}
pub(crate) fn read(path: &Path) -> Result<Show> {
    let bytes = store::bytes(path, 2 * 1024 * 1024)?;
    let data = if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        crate::text::read(path, 2)?
    } else {
        decode(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
    };
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    parse(&title, &data)
}
fn parse(fallback: &str, data: &str) -> Result<Show> {
    ensure!(!data.contains('\0'), "Invalid SongBeamer text");
    let mut header = BTreeMap::new();
    let mut lines = data.lines().peekable();
    let delimiter = |s: &str| matches!(s.trim(), "---" | "--" | "--A");
    for line in &mut lines {
        if delimiter(line) {
            break;
        }
        if let Some((k, v)) = line.strip_prefix('#').and_then(|s| s.split_once('=')) {
            ensure!(
                header.len() < 512 && k.len() <= 128,
                "Invalid SongBeamer header"
            );
            header.insert(k.to_ascii_lowercase(), v.trim());
        }
    }
    let get = |k: &str| header.get(k).copied().unwrap_or("");
    ensure!(!header.is_empty(), "Missing SongBeamer header");
    let title = if get("title").is_empty() {
        fallback
    } else {
        get("title")
    };
    let order = get("verseorder")
        .split(',')
        .filter_map(heading)
        .collect::<Vec<_>>()
        .join(" ");
    let mut chords = HashMap::<usize, Vec<(usize, String)>>::new();
    for item in unpack(get("chords"))
        .split(['\r', '\n'])
        .filter(|s| !s.is_empty())
    {
        let mut parts = item.splitn(3, ',');
        let x = parts
            .next()
            .context("Missing chord position")?
            .parse::<f64>()?;
        let y = parts
            .next()
            .context("Missing chord line")?
            .parse::<usize>()?;
        let key = parts
            .next()
            .context("Missing chord label")?
            .replace('<', "♭")
            .replace('=', "");
        ensure!(
            x.is_finite() && y <= 16384 && key.len() <= 128,
            "Invalid SongBeamer chord"
        );
        chords.entry(y).or_default().push((x.ceil() as usize, key));
    }
    let mut words = Words::default();
    let mut n = 0;
    let mut new = true;
    let mut current = String::new();
    for line in lines {
        if delimiter(line) {
            words.split()?;
            new = true;
            continue;
        }
        let label = if new { heading(line) } else { None };
        let marks = chords.remove(&n).unwrap_or_default();
        n += 1;
        if new {
            if let Some(code) = &label {
                current = code.clone();
            }
            let key = if current.is_empty() {
                "Verse"
            } else {
                &current
            };
            words.section(key, !order.is_empty())?;
            new = false;
        }
        if label.is_some() || line.starts_with("$$M=") {
            continue;
        }
        let mut text = line;
        if let Some((marker, rest)) = line.strip_prefix('#').and_then(|s| s.split_once(' ')) {
            if marker == "H" {
                continue;
            }
            if marker.len() <= 4
                && marker
                    .chars()
                    .all(|c| c == '#' || c.is_ascii_alphanumeric())
            {
                text = rest;
            }
        }
        if !text.trim().is_empty() || !marks.is_empty() {
            words.line(text, false, &marks)?;
        }
    }
    let meta = json!({"author":get("author"),"copyright":get("(c)"),"publisher":get("natcopyright"),"composer":get("melody"),"number":get("churchsongid"),"CCLI":get("ccli").chars().take_while(char::is_ascii_digit).collect::<String>(),"key":get("key"),"tempo":get("tempo"),"keywords":get("keywords")});
    words.finish(title, &order, "songbeamer", meta, &unpack(get("comments")))
}
pub(crate) fn write(s: &Show) -> Result<Vec<u8>> {
    const LIMIT: usize = 2 * 1024 * 1024;
    let mut header = String::from("\u{feff}#LangCount=1\r\n");
    let mut add = |k: &str, v: &str| -> Result<()> {
        ensure!(
            v.len() <= 16384 && !v.contains(['\0', '\r', '\n']),
            "Invalid SongBeamer metadata"
        );
        if !v.is_empty() {
            header.push_str(&format!("#{k}={v}\r\n"));
        }
        Ok(())
    };
    add("Title", s.name())?;
    for (k, field) in [
        ("Author", "author"),
        ("Melody", "composer"),
        ("(c)", "copyright"),
        ("NatCopyright", "publisher"),
        ("CCLI", "CCLI"),
        ("ChurchSongID", "number"),
        ("Key", "key"),
        ("Tempo", "tempo"),
    ] {
        let v = &s.data["meta"][field];
        match v {
            V::String(t) => add(k, t)?,
            V::Number(n) => add(k, &n.to_string())?,
            _ => (),
        }
    }
    let mut body = String::new();
    let mut marks = String::new();
    let mut n = 0;
    let mut seen = HashMap::<String, String>::new();
    let mut counts = HashMap::<String, usize>::new();
    let mut order = vec![];
    for c in s.cues.iter().filter(|c| !c.disabled) {
        let visible = |l: &&crate::Layer| {
            l.editable && l.image.is_none() && (!l.text.is_empty() || l.chords.is_some())
        };
        if c.layers.iter().filter(visible).next().is_none() {
            continue;
        }
        ensure!(order.len() < 1024, "Too many enabled slides for SongBeamer");
        if let Some(code) = seen.get(&c.id) {
            order.push(code.clone());
            continue;
        }
        let key = heading(&c.group).unwrap_or_else(|| "V".into());
        let key = key.trim_end_matches(|c: char| c.is_ascii_digit());
        let group = crate::text::group_name(key);
        let index = counts.entry(group.clone()).or_default();
        *index += 1;
        let label = format!("{group} {index}");
        seen.insert(c.id.clone(), label.clone());
        order.push(label.clone());
        body.push_str(&format!("---\r\n{label}\r\n"));
        n += 1;
        for layer in c.layers.iter().filter(visible) {
            for (i, line) in layer.text.split('\n').enumerate() {
                ensure!(
                    !line.contains(['\r', '\0'])
                        && !matches!(line.trim(), "---" | "--" | "--A")
                        && !line.starts_with("$$M="),
                    "Lyrics contain a reserved SongBeamer control line"
                );
                if line.starts_with('#') {
                    body.push_str("#1 ");
                }
                body.push_str(line);
                body.push_str("\r\n");
                if let Some(chords) = &layer.chords {
                    for mark in chords.marks(i) {
                        ensure!(
                            !mark.key.contains([',', '\r', '\n']) && mark.key.len() <= 128,
                            "Invalid SongBeamer chord"
                        );
                        marks.push_str(&format!(
                            "{},{},{}\r",
                            mark.pos,
                            n,
                            mark.key.replace('♭', "<")
                        ));
                    }
                }
                n += 1;
                ensure!(
                    body.len() + marks.len() <= LIMIT && n <= 8192,
                    "SongBeamer export too large"
                );
            }
        }
    }
    ensure!(!order.is_empty(), "No enabled lyrics to export");
    header.push_str(&format!("#VerseOrder={}\r\n", order.join(",")));
    if !marks.is_empty() {
        header.push_str(&format!("#Chords={}\r\n", STANDARD.encode(marks)));
    }
    header.push_str(&body);
    ensure!(header.len() <= LIMIT, "SongBeamer export exceeds 2 MiB");
    Ok(header.into_bytes())
}
