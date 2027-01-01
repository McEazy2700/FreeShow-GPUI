//! One immutable source snapshot per import. Opaque generated filenames isolate
//! FreeShow IDs from the filesystem. Editing creates a new revision and swaps
//! index.json atomically, leaving both the original folder and old file intact.
use crate::{
    Show,
    organization::{IndexWrite, lock_index},
    show::{ext, id, local_file, save, save_json, string},
};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_INDEX: u64 = 128 * 1024 * 1024;
const MAX_SHOWS: usize = 50_000;
const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

pub(super) fn regular(path: &Path) -> Result<fs::Metadata> {
    ensure!(local_file(path), "Choose a local library");
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && !link_like(&meta),
        "Expected a regular local file"
    );
    Ok(meta)
}
fn link_like(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x0400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}
pub(super) fn folder(path: &Path) -> bool {
    local_file(path)
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !link_like(&m))
}
pub(super) fn bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let size = regular(path)?.len();
    ensure!(size <= limit, "File exceeds {} MiB", limit >> 20);
    let mut buf = Vec::with_capacity(size as usize);
    File::open(path)?.take(limit + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= limit, "File changed during import");
    Ok(buf)
}
fn decode<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let raw = bytes(path, limit)?;
    Ok(serde_json::from_slice(
        raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw),
    )?)
}
pub(super) fn configuration(path: &Path, name: &str) -> Result<V> {
    if !folder(path) {
        return Ok(json!({}));
    }
    for filename in [
        format!("{name}.json"),
        format!("{}.json", name.to_uppercase()),
    ] {
        let config = path.join(filename);
        if config.symlink_metadata().is_ok() {
            let v: V = decode(&config, MAX_FILE)
                .with_context(|| format!("Cannot read {}", config.display()))?;
            ensure!(v.is_object(), "Invalid {name} metadata");
            return Ok(v);
        }
    }
    Ok(json!({}))
}
fn valid_token(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn clean(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}
fn name(v: &V) -> String {
    clean(string(&v["name"]), 256)
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    pub key: String,
    pub title: String,
    pub author: String,
    pub category: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub timestamps: [i64; 3],
    pub count: usize,
    pub favorite: bool,
    pub archived: bool,
    pub private: bool,
    pub locked: bool,
    pub search: String,
    file: String,
}
impl Entry {
    pub(super) fn from_show(show: &Show, file: String) -> Self {
        let s = &show.data;
        let author = clean(
            ["author", "artist", "composer"]
                .into_iter()
                .find_map(|a| s["meta"][a].as_str().filter(|s| !s.is_empty()))
                .unwrap_or_default(),
            128,
        );
        let mut search = format!(
            "{} {} {} {} {}",
            name(s),
            author,
            clean(string(&s["meta"]["number"]), 32),
            clean(string(&s["meta"]["title"]), 128),
            clean(string(&s["meta"]["CCLI"]), 32)
        );
        let number = [&s["quickAccess"]["number"], &s["meta"]["number"]]
            .into_iter()
            .find_map(|v| {
                v.as_str()
                    .filter(|v| !v.trim().is_empty())
                    .map(|v| clean(v, 32))
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        search.push(' ');
        search.push_str(&number);
        for cue in &show.cues {
            if search.len() >= 1250 {
                break;
            }
            search.push(' ');
            search.extend(cue.text.chars().take(320));
        }
        Self {
            key: show.key.clone(),
            title: name(s),
            category: string(&s["category"]).to_owned(),
            author,
            number,
            timestamps: ["modified", "created", "used"]
                .map(|k| s["timestamps"][k].as_i64().unwrap_or_default()),
            count: show.cues.len(),
            archived: false,
            favorite: crate::organization::favorite(show),
            private: s["private"] == true,
            locked: s["locked"] == true,
            search: search.to_lowercase(),
            file,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Plan {
    pub key: String,
    pub title: String,
    pub folder: String,
    pub count: usize,
    pub archived: bool,
    pub search: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Book {
    // Fingerprint of the exact bytes read or published. Older snapshots
    // need no migration, and stale operators cannot undo a newer restore.
    #[serde(skip)]
    stamp: [u8; 32],
    #[serde(default)]
    pub migration: Option<super::migration::Report>,
    #[serde(skip)]
    pub dir: PathBuf,
    pub name: String,
    pub source: PathBuf,
    pub entries: Vec<Entry>,
    pub categories: BTreeMap<String, V>,
    pub plans: Vec<Plan>,
    pub skipped: usize,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub extras: V,
}
fn discover(path: &Path, files: &mut Vec<PathBuf>, depth: usize, budget: &mut usize) -> Result<()> {
    for item in fs::read_dir(path)? {
        *budget = budget
            .checked_sub(1)
            .context("Library exceeds 100,000 directory entries")?;
        let entry = item?;
        let p = entry.path();
        let meta = p.symlink_metadata()?;
        if link_like(&meta) {
            continue;
        }
        if meta.is_dir() && depth > 0 {
            discover(&p, files, depth - 1, budget)?;
        }
        if meta.is_file() && ext(&p) == "show" {
            ensure!(
                files.len() < MAX_SHOWS,
                "Over 50,000 shows. Import a smaller folder"
            );
            files.push(p);
        }
    }
    Ok(())
}
fn plan_folder(v: &V, folders: &V) -> String {
    let mut key = string(&v["parent"]);
    let mut names = vec![];
    let mut seen = HashSet::new();
    while key != "/" && !key.is_empty() && names.len() < 16 && seen.insert(key) {
        let parent = &folders[key];
        if !parent.is_object() {
            break;
        }
        names.push(clean(string(&parent["name"]), 64));
        key = string(&parent["parent"]);
    }
    names.reverse();
    names.join(" / ")
}
pub(super) fn layout(path: &Path) -> Result<(PathBuf, PathBuf)> {
    ensure!(
        folder(path),
        "Choose a local FreeShow or Shows folder, not a link"
    );
    if folder(&path.join("Shows")) {
        return Ok((path.join("Shows"), path.join("Config")));
    }
    if path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("Shows"))
    {
        return Ok((path.to_owned(), path.with_file_name("Config")));
    }
    let cfg = if folder(&path.join("Config")) {
        path.join("Config")
    } else {
        path.to_owned()
    };
    Ok((path.to_owned(), cfg))
}

impl Book {
    pub fn scan(root: &Path, source: &Path) -> Result<Self> {
        let (shows, config) = layout(source)?;
        let mut paths = vec![];
        let depth = if shows == source && !source.ends_with("Shows") {
            0
        } else {
            6
        };
        discover(&shows, &mut paths, depth, &mut 100_000)?;
        ensure!(
            !paths.is_empty(),
            "No .show files. Select a FreeShow data root or Shows folder"
        );
        paths.sort();
        let mut settings = configuration(&config, "settings_synced")?;
        if settings["categories"].is_null() {
            let old = configuration(&config, "settings")?;
            settings["categories"] = old["categories"].clone();
        }
        let projects = configuration(&config, "projects")?;
        let mut categories: BTreeMap<String, V> = settings["categories"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, v)| v["name"].is_string())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut refs = json!({"projects":projects["projects"],"folders":projects["folders"],
            "overlays":configuration(&config,"overlays")?,"templates":configuration(&config,"templates")?});
        for k in [
            "effects",
            "actions",
            "variables",
            "globalTags",
            "actionTags",
            "mediaTags",
            "interactions",
            "variableTags",
        ] {
            if settings[k].is_object() {
                refs[k] = settings[k].take();
            }
        }
        for doc in refs["interactions"]
            .as_object_mut()
            .into_iter()
            .flat_map(|m| m.values_mut())
        {
            if let Some(fields) = doc.as_object_mut() {
                fields.retain(|key, _| matches!(key.as_str(), "name" | "inputs" | "options"));
            }
        }
        let media_root = if source
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("Shows"))
        {
            source.parent().unwrap_or(source)
        } else {
            source
        };
        relink(&mut refs, media_root);
        let mut plans = vec![];
        for (key, plan) in refs["projects"].as_object().into_iter().flatten() {
            if plan["deleted"] == true || !plan["shows"].is_array() {
                continue;
            }
            let folder = plan_folder(plan, &refs["folders"]);
            let title = name(plan);
            ensure!(plans.len() < MAX_SHOWS, "Too many projects");
            plans.push(Plan {
                key: key.clone(),
                search: format!("{title} {folder}").to_lowercase(),
                title,
                folder,
                count: plan["shows"].as_array().unwrap().len(),
                archived: plan["archived"] == true,
            });
        }
        plans.sort_by(|a, b| a.search.cmp(&b.search));
        fs::create_dir_all(root)?;
        let stage = tempfile::Builder::new()
            .prefix("staging-")
            .tempdir_in(root)?;
        let mut entries = vec![];
        let mut seen = HashSet::new();
        let mut warnings = vec![];
        let mut skipped = 0;
        let mut budget = MAX_TOTAL;
        for path in &paths {
            budget = budget
                .checked_sub(regular(path)?.len())
                .context("Library exceeds 2 GiB")?;
            let mut parse = || -> Result<Show> {
                let data = bytes(path, MAX_FILE)?;
                let mut s = Show::parse(std::str::from_utf8(&data)?)?;
                ensure!(
                    !s.key.is_empty()
                        && s.key.len() <= 512
                        && string(&s.data["category"]).len() <= 512,
                    "Invalid show or category ID"
                );
                relink(&mut s.data, media_root);
                if s.name().is_empty() {
                    s.data["name"] = json!(path.file_stem().unwrap_or_default().to_string_lossy());
                }
                ensure!(seen.insert(s.key.clone()), "Duplicate show ID");
                Ok(s)
            };
            match parse() {
                Ok(s) => {
                    let token = id();
                    save(&stage.path().join(format!("{token}.show")), &s.export()?)?;
                    let mut entry = Entry::from_show(&s, token);
                    super::tags::extend_search(&s, &refs["globalTags"], &mut entry.search);
                    if !entry.category.is_empty() {
                        let cat = categories
                            .entry(entry.category.clone())
                            .or_insert_with(|| json!({"name":entry.category}));
                        entry.archived = cat["isArchive"] == true;
                    }
                    entries.push(entry);
                }
                Err(e) => {
                    skipped += 1;
                    if warnings.len() < 20 {
                        warnings.push(format!(
                            "{} • {e}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                }
            }
        }
        ensure!(
            !entries.is_empty(),
            "No readable shows. {}",
            warnings.first().map_or("", String::as_str)
        );
        let mut book = Self {
            stamp: [0; 32],
            migration: None,
            dir: root.join(id()),
            extras: json!({}),
            source: source.to_owned(),
            name: source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            entries,
            categories,
            plans,
            skipped,
            warnings,
        };
        let data = serde_json::to_vec(&refs)?;
        ensure!(
            data.len() as u64 <= MAX_INDEX,
            "Configuration exceeds 128 MiB"
        );
        save(&stage.path().join("references.json"), &data)?;
        book.write_to(stage.path())?;
        fs::rename(stage.path(), &book.dir)?;
        let _ = stage.keep();
        Ok(book)
    }
    fn write_to(&mut self, dir: &Path) -> Result<()> {
        let data = serde_json::to_vec(self)?;
        ensure!(data.len() as u64 <= MAX_INDEX, "Index exceeds 128 MiB");
        save_json(&dir.join("label.json"), &self.name)?;
        save(&dir.join("index.json"), &data)?;
        self.stamp = Sha256::digest(&data).into();
        Ok(())
    }
    pub fn list(root: &Path) -> Result<Vec<(PathBuf, String)>> {
        if !root.try_exists()? {
            return Ok(vec![]);
        }
        let mut books = vec![];
        for entry in fs::read_dir(root)? {
            let path = entry?.path();
            if !valid_token(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .as_ref(),
            ) || !folder(&path)
            {
                continue;
            }
            let label = decode::<String>(&path.join("label.json"), 4096)
                .unwrap_or_else(|_| "Unreadable library".into());
            books.push((path, label));
        }
        books.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        Ok(books)
    }
    pub fn read(dir: &Path) -> Result<Self> {
        ensure!(folder(dir), "Missing library directory");
        let data = bytes(&dir.join("index.json"), MAX_INDEX)?;
        let mut b: Self =
            serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))?;
        b.stamp = Sha256::digest(&data).into();
        ensure!(
            b.entries.len() <= MAX_SHOWS && b.entries.iter().all(|e| valid_token(&e.file)),
            "Invalid library index"
        );
        b.dir = dir.to_owned();
        Ok(b)
    }
    pub(super) fn review_bytes(&self, index: usize, limit: u64) -> Result<Vec<u8>> {
        let entry = self.entries.get(index).context("Missing show")?;
        ensure!(
            folder(&self.dir) && valid_token(&entry.file),
            "Invalid library path"
        );
        bytes(&self.dir.join(format!("{}.show", entry.file)), limit)
    }
    pub fn load(&self, index: usize) -> Result<Show> {
        let entry = self.entries.get(index).context("Missing show")?;
        ensure!(valid_token(&entry.file), "Invalid library path");
        let raw = bytes(&self.dir.join(format!("{}.show", entry.file)), MAX_FILE)?;
        let show = Show::parse(std::str::from_utf8(&raw)?)?;
        ensure!(show.key == entry.key, "Library entry was replaced");
        Ok(show)
    }
    pub fn references(&self) -> Result<V> {
        let mut refs: V = decode(&self.dir.join("references.json"), MAX_INDEX)?;
        ensure!(refs.is_object(), "Invalid library configuration");
        for kind in [
            "actions",
            "effects",
            "templates",
            "overlays",
            "variables",
            "globalTags",
            "variableTags",
            "actionTags",
        ] {
            for (k, v) in self.extras[kind].as_object().into_iter().flatten() {
                ensure!(
                    refs[kind].is_object() || refs[kind].is_null(),
                    "Invalid {kind}"
                );
                refs[kind][k] = v.clone();
            }
        }
        Ok(refs)
    }
    pub fn category(&self, key: &str) -> String {
        let label = self.categories.get(key).map_or(key, |v| string(&v["name"]));
        match label {
            "" => "Uncategorized".into(),
            "category.song" | "song" => "Song".into(),
            "category.presentation" | "presentation" => "Presentation".into(),
            s => clean(s, 96),
        }
    }
    pub fn store(&mut self, index: Option<usize>, mut s: Show) -> Result<usize> {
        let token = id();
        if let Some(i) = index {
            let prior = self.entries.get(i).context("Missing show")?;
            ensure!(!prior.locked && s.key == prior.key, "Locked or stale show");
        } else {
            ensure!(self.entries.len() < MAX_SHOWS, "This library is full");
            s.key = id();
        }
        let bytes = s.export()?;
        ensure!(bytes.len() as u64 <= MAX_FILE, "Show exceeds 32 MiB");
        let mut entry = Entry::from_show(&s, token.clone());
        if s.data["quickAccess"]["tags"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
        {
            super::tags::extend_search(&s, &self.references()?["globalTags"], &mut entry.search);
        }
        let lock = self.lock_current()?;
        save(&self.dir.join(format!("{token}.show")), &bytes)?;
        let i = if let Some(i) = index {
            entry.favorite = self.entries[i].favorite;
            entry.archived = self.entries[i].archived;
            self.entries[i] = entry;
            i
        } else {
            self.entries.push(entry);
            self.entries.len() - 1
        };
        self.stage_index(lock)?.publish()?;
        Ok(i)
    }
    fn lock_current(&self) -> Result<File> {
        let lock = lock_index(&self.dir)?;
        let path = self.dir.join("index.json");
        let size = regular(&path)?.len();
        ensure!(size <= MAX_INDEX, "Library index exceeds 128 MiB");
        let mut hash = Sha256::new();
        let read = std::io::copy(&mut File::open(&path)?.take(MAX_INDEX + 1), &mut hash)?;
        ensure!(
            read == size && hash.finalize()[..] == self.stamp,
            "Library changed. Refresh it before editing"
        );
        Ok(lock)
    }
    fn stage_index(&mut self, lock: File) -> Result<IndexWrite> {
        let data = serde_json::to_vec(self)?;
        ensure!(data.len() as u64 <= MAX_INDEX, "Index exceeds 128 MiB");
        let write = IndexWrite::stage(&self.dir, lock, &data)?;
        self.stamp = Sha256::digest(&data).into();
        Ok(write)
    }
    pub fn persist(&mut self) -> Result<()> {
        let lock = self.lock_current()?;
        let write = self.stage_index(lock)?;
        // Only migration staging changes the display name. Archive never
        // rewrites a display label, references, show content or a service.
        if decode::<String>(&self.dir.join("label.json"), 4096)
            .ok()
            .as_ref()
            != Some(&self.name)
        {
            save_json(&self.dir.join("label.json"), &self.name)?;
        }
        write.publish()
    }

    pub(super) fn check_remote_archive(&self, i: usize, on: bool) -> Result<()> {
        let _lock = self.lock_current()?;
        let entry = self.entries.get(i).context("Show missing")?;
        ensure!(
            entry.archived != on
                && !entry.private
                && !entry.locked
                && self.entries.iter().filter(|e| e.key == entry.key).count() == 1,
            "Choose one unlocked public copy"
        );
        let s = self.load(i)?;
        ensure!(
            s.data.get("private").is_none_or(|v| v == false)
                && s.data.get("locked").is_none_or(|v| v == false)
                && name(&s.data) == entry.title
                && string(&s.data["category"]) == entry.category
                && !self
                    .categories
                    .get(&entry.category)
                    .is_some_and(|v| v["isArchive"] == true),
            "Check the library index"
        );
        Ok(())
    }
    pub(super) fn stage_archive(&self, indices: &[usize], on: bool) -> Result<(Self, IndexWrite)> {
        ensure!(
            (1..=1000).contains(&indices.len()),
            "Select 1 to 1,000 library shows"
        );
        let lock = self.lock_current()?;
        let mut next = self.clone();
        for &i in indices {
            let item = next.entries.get_mut(i).context("Show missing")?;
            ensure!(
                !item.locked && !item.private,
                "Choose unlocked public shows"
            );
            ensure!(item.archived != on, "Show selection changed");
            ensure!(
                !next
                    .categories
                    .get(&item.category)
                    .is_some_and(|v| v["isArchive"] == true),
                "Use Library to manage archived categories"
            );
            item.archived = on;
        }
        let write = next.stage_index(lock)?;
        Ok((next, write))
    }
}

// When a FreeShow data folder has moved between computers, relink only an
// unambiguous suffix under its Media or Audio tree. Never follow a shortcut,
// search by basename, guess among duplicates or dereference a network share.
pub(super) fn relocated(root: &Path, raw: &str) -> Option<PathBuf> {
    if raw.len() > 4096 || raw.contains("://") || !local_file(Path::new(raw)) {
        return None;
    }
    let parts = raw.split(['/', '\\']).collect::<Vec<_>>();
    let anchor = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("Media") || p.eq_ignore_ascii_case("Audio"))?;
    if anchor > 0
        && !matches!(parts[anchor - 1], "." | ".." | "")
        && !parts[anchor - 1].eq_ignore_ascii_case("FreeShow")
        && root
            .file_name()
            .is_none_or(|n| !n.eq_ignore_ascii_case(parts[anchor - 1]))
    {
        return None;
    }
    let tail = &parts[anchor..];
    if tail.len() < 2
        || tail.len() > 32
        || tail.iter().any(|s| {
            s.is_empty()
                || matches!(*s, "." | "..")
                || s.contains(':')
                || s.ends_with([' ', '.'])
                || s.chars().any(char::is_control)
        })
    {
        return None;
    }
    let mut resolved = root.to_owned();
    for dir in &tail[..tail.len() - 1] {
        resolved.push(dir);
        if !folder(&resolved) {
            return None;
        }
    }
    resolved.push(tail.last()?);
    if !matches!(
        ext(&resolved).as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "gif"
            | "bmp"
            | "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "avi"
            | "mp3"
            | "wav"
            | "m4a"
            | "aac"
            | "flac"
            | "ogg"
            | "wma"
            | "pdf"
            | "pptx"
    ) {
        return None;
    }
    regular(&resolved).ok()?;
    Some(resolved)
}
fn relink(v: &mut V, root: &Path) {
    match v {
        V::Array(values) => {
            for v in values {
                relink(v, root)
            }
        }
        V::Object(map) => {
            let media_id = map.get("type").and_then(V::as_str).is_some_and(|t| {
                matches!(t, "image" | "video" | "audio" | "pdf" | "ppt" | "media")
            });
            for (key, value) in map {
                if matches!(
                    key.as_str(),
                    "path" | "src" | "backgroundImage" | "backgroundPath"
                ) || key == "id" && media_id
                {
                    if let Some(raw) = value.as_str()
                        && let Some(local) = relocated(root, raw)
                    {
                        *value = json!(local);
                    }
                } else {
                    relink(value, root);
                }
            }
        }
        _ => {}
    }
}

impl Book {
    pub fn create(root: &Path, title: &str) -> Result<Self> {
        let title = title.trim();
        ensure!(
            !title.is_empty() && title.len() <= 128,
            "Enter a library name up to 128 bytes"
        );
        fs::create_dir_all(root)?;
        let stage = tempfile::Builder::new()
            .prefix("staging-")
            .tempdir_in(root)?;
        let mut book = Self {
            stamp: [0; 32],
            migration: None,
            dir: root.join(id()),
            source: PathBuf::from("Local library"),
            name: title.to_owned(),
            entries: vec![],
            plans: vec![],
            categories: BTreeMap::new(),
            extras: json!({}),
            warnings: vec![],
            skipped: 0,
        };
        save_json(&stage.path().join("references.json"), &json!({}))?;
        book.write_to(stage.path())?;
        fs::rename(stage.path(), &book.dir)?;
        let _ = stage.keep();
        Ok(book)
    }
    pub fn new_category(&mut self, label: &str) -> Result<String> {
        let label = label.trim();
        ensure!(
            !label.is_empty() && label.len() <= 128,
            "Use a category name up to 128 bytes"
        );
        if let Some(k) = self
            .categories
            .keys()
            .find(|k| self.category(k).eq_ignore_ascii_case(label))
        {
            return Ok(k.clone());
        }
        let key = id();
        self.categories
            .insert(key.clone(), json!({"name":label,"icon":null}));
        Ok(key)
    }
}
