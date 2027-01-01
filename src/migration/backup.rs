//! Read upstream Backups/<timestamp>.zip and pre-ZIP backup directories.
//! Use names only to classify entries. No archive-controlled path is written.
use super::*;
use async_zip::base::read::seek::ZipFileReader;
use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
use std::{collections::HashSet, fs::File, path::Path};
const MAX_ONE: u64 = 32 * 1024 * 1024;
const MAX_LEGACY: u64 = 128 * 1024 * 1024;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
const MAX_COUNT: usize = 50_000;

#[derive(Clone, Copy)]
enum Kind {
    Store(&'static str),
    Show,
    Legacy,
}
impl Kind {
    fn limit(self) -> u64 {
        if matches!(self, Self::Legacy) {
            MAX_LEGACY
        } else {
            MAX_ONE
        }
    }
}
fn classify(key: &str) -> Option<Kind> {
    if key.starts_with("shows/") && key.ends_with(".show") {
        return Some(Kind::Show);
    }
    let filename = key.strip_prefix("config/").unwrap_or(key);
    if filename == "shows_content.json" {
        return Some(Kind::Legacy);
    }
    let name = match filename {
        "synced_settings.json" | "settings_synced.json" => "settings_synced",
        "settings.json" => "settings",
        "projects.json" => "projects",
        "overlays.json" => "overlays",
        "templates.json" => "templates",
        "themes.json" => "themes",
        "stage.json" => "stage",
        "events.json" => "events",
        _ => return None,
    };
    Some(Kind::Store(name))
}
fn key(raw: &str) -> Result<String> {
    let normalized = raw.replace('\\', "/");
    ensure!(
        raw.len() <= 2048
            && !raw.contains(':')
            && !raw.chars().any(char::is_control)
            && normalized
                .trim_end_matches('/')
                .split('/')
                .all(|p| !matches!(p, "" | ".." | ".")),
        "Unsafe member name in backup"
    );
    Ok(normalized.to_ascii_lowercase())
}
struct Extract<'a> {
    dest: &'a Path,
    seen: HashSet<String>,
    stores: HashSet<&'static str>,
    count: usize,
    total: u64,
}
impl<'a> Extract<'a> {
    fn new(dest: &'a Path) -> Result<Self> {
        fs::create_dir_all(dest.join("Shows"))?;
        fs::create_dir_all(dest.join("Config"))?;
        Ok(Self {
            dest,
            seen: HashSet::new(),
            stores: HashSet::new(),
            count: 0,
            total: 0,
        })
    }
    fn reserve(&mut self, name: &str, size: u64) -> Result<Option<Kind>> {
        let k = key(name)?;
        let Some(kind) = classify(&k) else {
            return Ok(None);
        };
        ensure!(self.seen.insert(k), "Duplicate backup member");
        ensure!(size <= kind.limit(), "Oversized backup document");
        self.total = self
            .total
            .checked_add(size)
            .context("Invalid backup size")?;
        ensure!(self.total <= MAX_TOTAL, "Backup exceeds 2 GiB of documents");
        Ok(Some(kind))
    }
    fn show(&mut self, data: &[u8]) -> Result<()> {
        ensure!(
            self.count < MAX_COUNT && data.len() as u64 <= MAX_ONE,
            "Too many or oversized shows"
        );
        self.count += 1;
        fs::write(
            self.dest
                .join("Shows")
                .join(format!("{:06}.show", self.count)),
            data,
        )?;
        Ok(())
    }
    fn write(&mut self, kind: Kind, data: &[u8]) -> Result<()> {
        match kind {
            Kind::Show => self.show(data),
            Kind::Store(name) => {
                ensure!(self.stores.insert(name), "Duplicate {name} store in backup");
                let path = self.dest.join("Config").join(format!("{name}.json"));
                if matches!(name, "settings" | "settings_synced") {
                    // Do not copy server, device or account settings even to
                    // the temporary extraction folder.
                    let mut doc: V =
                        serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))?;
                    if name == "settings" {
                        super::general::sanitize(&mut doc);
                    }
                    doc.as_object_mut()
                        .context("Invalid backup settings")?
                        .retain(|k, _| {
                            if name == "settings" {
                                matches!(
                                    k.as_str(),
                                    "categories"
                                        | "slidesOptions"
                                        | "fullColors"
                                        | "labelsDisabled"
                                        | "special"
                                        | "resized"
                                        | "drawer"
                                        | "language"
                                )
                            } else {
                                matches!(
                                    k.as_str(),
                                    "categories"
                                        | "groups"
                                        | "styles"
                                        | "timers"
                                        | "overlayCategories"
                                        | "templateCategories"
                                        | "customMetadata"
                                        | "scriptureSettings"
                                        | "effects"
                                        | "actions"
                                        | "variables"
                                        | "globalTags"
                                        | "actionTags"
                                        | "mediaTags"
                                        | "variableTags"
                                        | "interactions"
                                )
                            }
                        });
                    if let Some(map) = doc.get_mut("interactions").and_then(V::as_object_mut) {
                        for row in map.values_mut().filter_map(V::as_object_mut) {
                            row.retain(|key, _| {
                                matches!(key.as_str(), "name" | "inputs" | "options")
                            });
                        }
                    }
                    fs::write(path, serde_json::to_vec(&doc)?)?;
                } else {
                    fs::write(path, data)?;
                }
                Ok(())
            }
            Kind::Legacy => {
                let docs: V =
                    serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))?;
                for (id, doc) in docs.as_object().context("Missing SHOWS_CONTENT table")? {
                    self.show(&serde_json::to_vec(&(id, doc))?)?;
                }
                Ok(())
            }
        }
    }
}
pub(super) async fn unpack(path: &Path, dest: &Path) -> Result<()> {
    ensure!(
        store::regular(path)?.len() <= MAX_TOTAL,
        "Choose a FreeShow backup ZIP up to 2 GiB"
    );
    let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(File::open(path)?))).await?;
    let mut extract = Extract::new(dest)?;
    ensure!(
        zip.file().entries().len() <= MAX_COUNT + 4096,
        "Too many backup members"
    );
    for i in 0..zip.file().entries().len() {
        let e = &zip.file().entries()[i];
        let size = e.uncompressed_size();
        let checksum = e.crc32();
        let Some(kind) = extract.reserve(e.filename().as_str()?, size)? else {
            continue;
        };
        let mut bytes = Vec::new();
        let mut reader = zip.reader_without_entry(i).await?;
        (&mut reader).take(size + 1).read_to_end(&mut bytes).await?;
        ensure!(
            bytes.len() as u64 == size && reader.compute_hash() == checksum,
            "Damaged ZIP member • size or checksum mismatch"
        );
        extract.write(kind, &bytes)?;
    }
    ensure!(
        extract.count > 0,
        "This ZIP has no FreeShow shows. Select a full library backup"
    );
    Ok(())
}
pub(super) fn directory(path: &Path, dest: &Path) -> Result<()> {
    let mut extract = Extract::new(dest)?;
    let mut stack = vec![(path.to_owned(), String::new(), 0)];
    let mut budget = 100_000usize;
    while let Some((dir, prefix, depth)) = stack.pop() {
        for entry in fs::read_dir(dir)? {
            budget = budget.checked_sub(1).context("Too many backup files")?;
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let name = format!("{prefix}{name}");
            if store::folder(&path) {
                if depth < 6
                    && (depth > 0
                        || matches!(name.to_ascii_lowercase().as_str(), "shows" | "config"))
                {
                    stack.push((path, format!("{name}/"), depth + 1));
                }
                continue;
            }
            if classify(&name.to_ascii_lowercase()).is_none() {
                continue;
            }
            let Some(kind) = extract.reserve(&name, store::regular(&path)?.len())? else {
                continue;
            };
            let bytes = store::bytes(&path, kind.limit())?;
            extract.write(kind, &bytes)?;
        }
    }
    ensure!(extract.count > 0, "No FreeShow shows in this backup");
    Ok(())
}
