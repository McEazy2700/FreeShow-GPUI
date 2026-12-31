//! FreeShow archives use JavaScript's signed 32-bit path hash, computed over UTF-16.
//! A member name is only a lookup key. It never decides the extraction path.
use super::*;
use async_zip::{
    Compression, ZipEntryBuilder,
    base::{read::seek::ZipFileReader, write::ZipFileWriter},
};
use futures::io::{AllowStdIo, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};
use std::{
    collections::{BTreeSet, HashSet},
    io::Write,
};

const MAX_MEDIA: u64 = 128 * 1024 * 1024;
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
const MAX_ASSETS: usize = 10000;

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}
pub(super) fn asset_name(path: &str) -> String {
    let name = basename(path);
    let (base, suffix) = name
        .rfind('.')
        .filter(|pos| *pos > 0)
        .map(|i| name.split_at(i))
        .unwrap_or((name, ""));
    let hash = path
        .encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32));
    let prefix = if hash < 0 { 'i' } else { 'a' };
    format!("{base}__{prefix}{}{suffix}", hash.unsigned_abs())
}
fn lookup<'a>(paths: &'a HashMap<String, String>, path: &str) -> Option<&'a String> {
    paths.get(&path.replace('\\', "/"))
}
fn relink(v: &mut V, paths: &HashMap<String, String>) -> Result<()> {
    match v {
        V::Array(items) => {
            for item in items {
                relink(item, paths)?
            }
        }
        V::Object(items) => {
            let mut changed = Vec::new();
            for (k, v) in items.iter_mut() {
                if matches!(
                    k.as_str(),
                    "path" | "id" | "src" | "backgroundImage" | "backgroundPath"
                ) && let Some(p) = lookup(paths, string(v))
                {
                    *v = V::String(p.clone());
                } else if k == "files"
                    && let Some(files) = v.as_array_mut()
                {
                    for entry in files {
                        if let Some(p) = lookup(paths, string(entry)) {
                            *entry = V::String(p.clone());
                        }
                    }
                } else {
                    relink(v, paths)?;
                }
                // The top-level media table uses paths as keys.
                if let Some(p) = lookup(paths, k) {
                    changed.push((k.clone(), p.clone()));
                }
            }
            for (from, to) in changed {
                if from != to {
                    ensure!(!items.contains_key(&to), "Media key collision");
                    if let Some(value) = items.remove(&from) {
                        items.insert(to, value);
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) async fn unpack(file: File, folder: &Path) -> Result<V> {
    let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(file))).await?;
    let mut names = HashMap::new();
    ensure!(
        zip.file().entries().len() <= MAX_ASSETS + 1,
        "Too many archive entries"
    );
    for (i, e) in zip.file().entries().iter().enumerate() {
        let filename = e.filename().as_str()?.to_owned();
        ensure!(
            names.insert(filename, (i, e.crc32())).is_none(),
            "Duplicate archive member"
        );
    }
    let &(index, checksum) = names
        .get("data.json")
        .context("No project data in archive")?;
    let mut bytes = vec![];
    {
        let mut reader = zip.reader_without_entry(index).await?;
        (&mut reader)
            .take(MAX_JSON + 1)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(
            bytes.len() as u64 <= MAX_JSON && reader.compute_hash() == checksum,
            "Invalid project data"
        );
    }
    let mut data: V = serde_json::from_slice(&bytes)?;
    let mut paths = HashMap::new();
    let mut used = HashSet::new();
    let mut budget = MAX_TOTAL;
    let mut buf = vec![0u8; 65536];
    let files = data["files"].as_array().map_or(&[][..], Vec::as_slice);
    ensure!(files.len() <= MAX_ASSETS, "Too many files in archive");
    for path in files.iter().filter_map(V::as_str) {
        if lookup(&paths, path).is_some() || !is_media(path) {
            continue;
        }
        let Some(&(i, crc)) = names
            .get(&asset_name(path))
            .or_else(|| names.get(basename(path)))
        else {
            // FreeShow omits unavailable assets but leaves their paths in the manifest.
            continue;
        };
        ensure!(
            used.insert(i),
            "Ambiguous media entries for {}",
            basename(path)
        );
        let mut reader = zip.reader_without_entry(i).await?;
        let dest = folder.join(format!("{}.{}", id(), ext(Path::new(path))));
        let mut output = File::create_new(&dest)?;
        let mut count = 0;
        loop {
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure!(
                count <= MAX_MEDIA && budget >= n as u64,
                "Media exceeds extraction limits"
            );
            budget -= n as u64;
            output.write_all(&buf[..n])?;
        }
        ensure!(reader.compute_hash() == crc, "Damaged media in archive");
        output.sync_all()?;
        paths.insert(path.replace('\\', "/"), dest.to_string_lossy().into_owned());
    }
    relink(&mut data, &paths)?;
    Ok(data)
}

fn is_media(path: &str) -> bool {
    if ["data:", "blob:", "http:", "https:", "freeshow-protected:"]
        .iter()
        .any(|p| path.starts_with(p))
    {
        return false;
    }
    matches!(
        ext(Path::new(path)).as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "bmp"
            | "mp3"
            | "wav"
            | "wma"
            | "m4a"
            | "aac"
            | "flac"
            | "ogg"
            | "mp4"
            | "webm"
            | "mov"
            | "m4v"
            | "mkv"
            | "avi"
            | "wmv"
            | "pdf"
            | "ppt"
            | "pptx"
    )
}
fn references(data: &V) -> BTreeSet<String> {
    fn add(files: &mut BTreeSet<String>, v: &V) {
        if let Some(p) = v.as_str()
            && is_media(p)
        {
            files.insert(p.into());
        }
    }
    fn items(files: &mut BTreeSet<String>, slide: &V) {
        for item in slide["items"].as_array().into_iter().flatten() {
            add(files, &item["src"]);
        }
        add(files, &slide["settings"]["backgroundImage"]);
    }
    fn referenced(options: &V, keys: &mut HashSet<String>) {
        if let Some(key) = options["background"].as_str() {
            keys.insert(key.into());
        }
        for key in options["audio"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(V::as_str)
        {
            keys.insert(key.into());
        }
    }
    let mut files = BTreeSet::new();
    if data["overlay"]["items"].is_array() && data["project"].is_null() {
        items(&mut files, &data["overlay"]);
        return files;
    }
    if data["template"]["items"].is_array() {
        items(&mut files, &data["template"]);
        add(&mut files, &data["template"]["settings"]["backgroundPath"]);
        return files;
    }
    for entry in data["project"]["shows"].as_array().into_iter().flatten() {
        if matches!(
            string(&entry["type"]),
            "image" | "video" | "audio" | "pdf" | "ppt"
        ) {
            add(&mut files, &entry["id"]);
        }
    }
    for show in data["shows"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        let mut keys = HashSet::new();
        for layout in show["layouts"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            for entry in layout["slides"].as_array().into_iter().flatten() {
                referenced(entry, &mut keys);
                for child in entry["children"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                {
                    referenced(child, &mut keys);
                }
            }
        }
        for key in keys {
            let asset = &show["media"][key];
            add(&mut files, asset.get("path").unwrap_or(&asset["id"]));
        }
        for slide in show["slides"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            items(&mut files, slide);
        }
    }
    for slide in data["overlays"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        items(&mut files, slide);
    }
    files
}

// Avoid packing unrelated files from a forged project manifest. Only active
// references are considered, with a regular local file and a known signature.
fn validate_media(file: &mut File, path: &Path) -> Result<()> {
    use std::io::Seek;
    let mut h = [0u8; 16];
    let n = file.read(&mut h)?;
    file.rewind()?;
    let h = &h[..n];
    let valid = match ext(path).as_str() {
        "jpg" | "jpeg" => h.starts_with(&[255, 216, 255]),
        "png" => h.starts_with(b"\x89PNG\r\n\x1a\n"),
        "gif" => h.starts_with(b"GIF8"),
        "bmp" => h.starts_with(b"BM"),
        "webp" => h.get(8..12) == Some(b"WEBP"),
        "mp3" | "aac" => {
            h.starts_with(b"ID3") || (h.len() >= 2 && h[0] == 255 && h[1] & 0xe0 == 0xe0)
        }
        "wav" | "avi" => h.starts_with(b"RIFF") || h.starts_with(b"RF64"),
        "flac" => h.starts_with(b"fLaC"),
        "ogg" => h.starts_with(b"OggS"),
        "mkv" | "webm" => h.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "wmv" | "wma" => h.starts_with(&[0x30, 0x26, 0xb2, 0x75]),
        "mp4" | "mov" | "m4v" | "m4a" => matches!(
            h.get(4..8),
            Some(b"ftyp" | b"wide" | b"moov" | b"mdat" | b"free")
        ),
        "pdf" => h.starts_with(b"%PDF-"),
        "ppt" => h.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]),
        "pptx" => h.starts_with(b"PK\x03\x04"),
        _ => false,
    };
    ensure!(
        valid,
        "Unsupported or mismatched media file {}",
        path.display()
    );
    Ok(())
}

pub(crate) async fn pack(mut data: V, destination: &Path) -> Result<usize> {
    let files = references(&data);
    ensure!(files.len() <= MAX_ASSETS, "Too many assets");
    data["files"] = json!(files);
    let json = serde_json::to_vec(&data)?;
    ensure!(json.len() as u64 <= MAX_JSON, "Project data exceeds 64 MiB");
    let mut output =
        tempfile::NamedTempFile::new_in(destination.parent().context("Invalid export folder")?)?;
    {
        let mut zip = ZipFileWriter::new(BufWriter::new(AllowStdIo::new(output.as_file_mut())))
            .force_no_zip64();
        let mut names = HashSet::new();
        let mut budget = MAX_TOTAL;
        let mut chunk = vec![0u8; 65536];
        for raw in &files {
            let path = Path::new(raw);
            ensure!(
                crate::show::local_file(path) && path.is_absolute() && !raw.contains('\0'),
                "Select an absolute local media file for {}",
                path.display()
            );
            ensure!(
                path != destination,
                "Choose an export location separate from the media"
            );
            let info = path
                .symlink_metadata()
                .with_context(|| format!("Missing file {}", path.display()))?;
            ensure!(
                info.file_type().is_file(),
                "Expected a regular file at {}",
                path.display()
            );
            let size = info.len();
            ensure!(
                size <= MAX_MEDIA && size <= budget,
                "Media exceeds the project size limits"
            );
            budget -= size;
            let name = if data["overlay"]["items"].is_array() && data["project"].is_null() {
                let leaf = basename(raw);
                ensure!(
                    !leaf.is_empty() && !leaf.contains(':') && !leaf.chars().any(char::is_control),
                    "Unsupported overlay media file name"
                );
                leaf.to_owned()
            } else {
                asset_name(raw)
            };
            ensure!(
                names.insert(name.clone()),
                "Conflicting archive name {name}"
            );
            let mut file = File::open(path)?;
            validate_media(&mut file, path)?;
            let entry = ZipEntryBuilder::new(name.into(), Compression::Stored).size(size, size);
            let mut writer = zip.write_entry_stream(entry).await?;
            let mut count = 0;
            loop {
                let n = file.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                count += n as u64;
                ensure!(count <= size, "Media file changed during export");
                writer.write_all(&chunk[..n]).await?;
            }
            ensure!(count == size, "Media file changed during export");
            writer.close().await?;
        }
        zip.write_entry_whole(
            ZipEntryBuilder::new("data.json".into(), Compression::Deflate),
            &json,
        )
        .await?;
        zip.close().await?.flush().await?;
    }
    output.as_file().sync_all()?;
    output.persist(destination)?;
    Ok(files.len())
}
