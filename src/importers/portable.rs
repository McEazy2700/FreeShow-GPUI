use super::*;
use async_zip::base::read::seek::ZipFileReader;
use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
use std::{collections::HashSet, fs::File, io::Write};
const JSON_BYTES: u64 = 16 * 1024 * 1024;
const PACK_BYTES: u64 = 256 * 1024 * 1024;

// VideoPsalm songbook files may use bare property names and literal line
// breaks inside strings. Quote keys only at object boundaries and leave
// punctuation, escaping and Unicode within the original strings intact.
fn normalize(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    let mut after_separator = false;
    let mut tokens = 0;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '\\' => {
                    out.push(c);
                    out.push(chars.next().context("Truncated escape")?);
                }
                '"' => {
                    quoted = false;
                    out.push(c);
                }
                '\n' => out.push_str("\\n"),
                '\r' => {
                    if chars.peek() != Some(&'\n') {
                        out.push_str("\\n")
                    }
                }
                '\t' => out.push_str("\\t"),
                _ => out.push(c),
            }
        } else {
            if c.is_whitespace() {
                out.push(c);
                continue;
            }
            if after_separator && (c.is_ascii_alphabetic() || c == '_') {
                let mut token = c.to_string();
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
                {
                    token.push(chars.next().unwrap());
                }
                while chars.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&':') {
                    out.push('"');
                    out.push_str(&token);
                    out.push('"');
                } else {
                    out.push_str(&token);
                }
                after_separator = false;
                continue;
            }
            if matches!(c, ',' | '{' | '[' | ':') {
                tokens += 1;
                ensure!(tokens < 1_200_000, "Too many JSON elements");
            }
            quoted = c == '"';
            after_separator = matches!(c, '{' | ',');
            out.push(c);
        }
    }
    ensure!(!quoted, "Unclosed JSON string");
    Ok(out)
}
fn field(v: &V) -> String {
    match v {
        V::String(s) => s.clone(),
        V::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
fn song(v: &V, album: &str) -> Result<Show> {
    let verses = v["Verses"].as_array().context("Missing verses")?;
    ensure!(
        !verses.is_empty() && verses.len() <= 1024,
        "Invalid verse count"
    );
    let sequence = string(&v["Sequence"]);
    ensure!(sequence.len() <= 8192, "Verse sequence too long");
    let mut seen = HashSet::new();
    let mut order = vec![];
    let mut unique = vec![];
    for item in sequence.split_whitespace() {
        let code = item.to_ascii_uppercase();
        let alias = match code.as_bytes().first() {
            Some(b'S') => format!("V{}", &code[1..]),
            Some(b'R') => format!("C{}", &code[1..]),
            _ => code,
        };
        ensure!(alias.len() <= 64, "Invalid section name");
        if seen.insert(alias.clone()) {
            unique.push(alias.clone());
        }
        order.push(alias);
    }
    let mut words = Words::default();
    for (i, verse) in verses.iter().enumerate() {
        let code = unique
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("V{}", i + 1));
        words.section(&code, true)?;
        let value = verse["Text"].as_str().context("Missing verse text")?;
        for line in value.replace("<br>", "\n").replace("<br/>", "\n").lines() {
            let line = line.replace("<fNirmala UI>", "").replace("</f>", "");
            if !line.trim().is_empty() {
                words.line(&line, true, &[])?;
            }
        }
    }
    let meta = json!({"number":field(&v["ID"]),"artist":album,"author":field(&v["Author"]),"composer":field(&v["Composer"]),"copyright":field(&v["Copyright"]),"CCLI":field(&v["CCLI"]),"key":field(&v["Key"])});
    let notes = ["Memo1", "Memo2", "Memo3"]
        .iter()
        .filter_map(|k| v[*k].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let arrangement = if unique.len() == verses.len() {
        order.join(" ")
    } else {
        String::new()
    };
    let mut result = words.finish(
        string(&v["Text"]).trim(),
        &arrangement,
        "videopsalm",
        meta,
        &notes,
    )?;
    result.data["gpuiSongId"] = json!(string(&v["Guid"]));
    Ok(result)
}
fn parse(out: &mut Sink, data: &str) -> Result<()> {
    let doc: V = serde_json::from_str(&normalize(data)?)?;
    let songs = doc["Songs"]
        .as_array()
        .context("Expected a VideoPsalm songbook")?;
    let album = string(&doc["Text"]);
    ensure!(album.len() <= 1024, "Songbook title is too long");
    for entry in songs {
        out.push("VideoPsalm", song(entry, album))?;
    }
    Ok(())
}
pub(super) fn videopsalm(out: &mut Sink, path: &Path) -> Result<()> {
    use std::io::Read;
    let mut magic = [0u8; 4];
    File::open(path)?.read_exact(&mut magic)?;
    if &magic == b"PK\x03\x04" {
        futures::executor::block_on(archive(out, path, true))
    } else {
        parse(out, &crate::text::read(path, 16)?)
    }
}
pub(super) fn safe_member(raw: &str) -> Result<String> {
    let name = raw.replace('\\', "/").to_ascii_lowercase();
    ensure!(
        !name.starts_with('/')
            && !name.contains(['\0', ':'])
            && !name.split('/').any(|s| s == ".."),
        "Unsafe ZIP member"
    );
    Ok(name)
}
pub(super) async fn archive(out: &mut Sink, path: &Path, vpc: bool) -> Result<()> {
    ensure!(
        store::regular(path)?.len() <= PACK_BYTES,
        "Use a ZIP file up to 256 MiB"
    );
    let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(File::open(path)?))).await?;
    let count = zip.file().entries().len();
    ensure!(count <= 8192, "Too many ZIP entries");
    let stage = tempfile::tempdir()?;
    let mut databases = vec![];
    let mut parent = None;
    let mut bytes = 0;
    let mut names = HashSet::new();
    let mut parsed = 0;
    for i in 0..count {
        ensure!(out.deadline > Instant::now(), "Import timed out");
        let entry = &zip.file().entries()[i];
        let name = safe_member(entry.filename().as_str()?)?;
        let (folder, base) = name.rsplit_once('/').unwrap_or(("", &name));
        let json = vpc && (base.ends_with(".json") || base.ends_with(".vpc") || base == "songbook");
        let db = !vpc
            && (matches!(
                base,
                "songs.db" | "songwords.db" | "songswords.db" | "songs.sqlite" | "songs.sqlite3"
            ) || base.ends_with(".sps"));
        if !vpc && (base.ends_with("-wal") || base.ends_with("-journal")) {
            anyhow::bail!("Backup contains an active database journal");
        }
        if !json && !db {
            continue;
        }
        ensure!(
            names.insert(base.to_owned()),
            "Duplicate ZIP songbook member"
        );
        let size = entry.uncompressed_size();
        let crc = entry.crc32();
        ensure!(
            size <= PACK_BYTES && (!json || size <= JSON_BYTES),
            "Songbook ZIP entry too large"
        );
        bytes += size;
        ensure!(
            bytes <= PACK_BYTES && parsed < 16,
            "Too many songbooks in one ZIP"
        );
        parsed += 1;
        let mut reader = zip.reader_without_entry(i).await?;
        if json {
            let mut raw = vec![];
            (&mut reader).take(size + 1).read_to_end(&mut raw).await?;
            ensure!(
                raw.len() as u64 == size && reader.compute_hash() == crc,
                "Damaged songbook ZIP data"
            );
            parse(out, std::str::from_utf8(&raw)?)?;
        } else {
            ensure!(
                parent.get_or_insert_with(|| folder.to_owned()).as_str() == folder,
                "Choose one database directory at a time"
            );
            let p = stage.path().join(format!("database-{i}"));
            let mut file = File::create_new(&p)?;
            let mut buf = vec![0; 65536];
            let mut n = 0;
            loop {
                let count = reader.read(&mut buf).await?;
                if count == 0 {
                    break;
                }
                n += count as u64;
                ensure!(n <= size, "ZIP entry exceeds declared size");
                file.write_all(&buf[..count])?;
            }
            ensure!(
                n == size && reader.compute_hash() == crc,
                "Damaged database ZIP entry"
            );
            databases.push(p);
        }
    }
    ensure!(parsed > 0, "No supported songbooks in the archive");
    if !databases.is_empty() {
        let files = databases.iter().map(|p| p.as_path()).collect::<Vec<_>>();
        super::database::import(out, &files, stage.path())?;
    }
    Ok(())
}
