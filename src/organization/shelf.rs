//! Project Home is a revisioned index of immutable, local snapshots. Original
//! snapshots retain their filenames. New versions have a separate namespace
//! per project. A recovery only moves the head in the atomic index.
use super::*;
use crate::show::local_file;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufReader, BufWriter, ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const MAX_INDEX: u64 = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 24;
const MAX_PROJECT: u64 = 256 * 1024 * 1024;
const MAX_VERSIONS: usize = 1024;
const MAX_TIME: i64 = 253402300799999;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Version {
    pub(super) id: String,
    pub(super) saved_at: i64,
    pub(super) count: usize,
    pub(super) date: String,
}
// Keep the legacy representation for unchanged rows so upgrading a large
// profile does not spend its remaining index budget on empty histories.
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Item {
    pub(super) name: String,
    pub(super) parent: String,
    // Legacy folders store a literal null. A missing field is ambiguous.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub(super) count: Option<usize>,
    pub(super) date: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) archived: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) template: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) opens: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) last_opened: i64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) saved_at: i64,
    // None addresses the original <project>.fsproject, including old profiles.
    #[serde(default, skip_serializing_if = "is_default")]
    head: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(super) versions: Vec<Version>,
}
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Shelf {
    pub(super) revision: u64,
    #[serde(deserialize_with = "unique_items")]
    pub(super) items: BTreeMap<String, Item>,
}

// BTreeMap normally accepts repeated JSON keys, silently discarding a
// previous entry. Reject ambiguous ownership before resolving any file.
fn unique_items<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, Item>, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Items;
    impl<'de> Visitor<'de> for Items {
        type Value = BTreeMap<String, Item>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a project and folder index")
        }
        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut items = BTreeMap::new();
            while let Some((id, item)) = map.next_entry::<String, Item>()? {
                if items.len() >= 20000 || items.insert(id, item).is_some() {
                    return Err(M::Error::custom(
                        "Duplicate project ID or more than 20,000 entries",
                    ));
                }
            }
            Ok(items)
        }
    }
    d.deserialize_map(Items)
}

fn valid(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit())
}

pub(super) enum Change {
    Add {
        parent: String,
        name: String,
        project: Option<Project>,
    },
    Rename(String, String),
    Move(String, String),
    Empty(String),
    Archive(String, bool),
    Template(String, bool),
    Opened(String),
    Duplicate {
        key: String,
        parent: String,
        name: String,
    },
    Update(String, Project),
    Restore(String, String),
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x0400 != 0 // symlinks and directory junctions
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
pub(super) fn directory(root: &Path, create: bool) -> Result<bool> {
    ensure!(local_file(root), "Use a local project folder");
    if create {
        fs::create_dir_all(root)?;
    }
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            ensure!(meta.is_dir() && !linked(&meta), "Unsafe project folder");
            Ok(true)
        }
        Err(e) if !create && e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Use the checked handle throughout, even when deserializing a large file.
fn regular(path: &Path, lock: bool) -> Result<Option<File>> {
    let check = |m: &Metadata| m.is_file() && !linked(m);
    match path.symlink_metadata() {
        Ok(m) => ensure!(check(&m), "Expected a regular local project file"),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !lock {
                return Ok(None);
            }
        }
        Err(e) => return Err(e.into()),
    }
    let mut opts = OpenOptions::new();
    opts.read(true).create(lock).write(lock).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = opts.open(path)?;
    ensure!(check(&file.metadata()?), "Unsafe project file");
    Ok(Some(file))
}

// An index is the single commit point shared by local and API edits. Hold
// the advisory lock until publication, including the return trip to GPUI.
// A cancelled remote request just drops its unpublished temporary file.
pub(crate) fn lock_index(root: &Path) -> Result<File> {
    ensure!(directory(root, false)?, "Missing index folder");
    let lock = regular(&root.join(".lock"), true)?.context("Cannot lock index")?;
    lock.try_lock().context("Index is busy")?;
    Ok(lock)
}
pub(crate) struct IndexWrite {
    _lock: File,
    staged: tempfile::NamedTempFile,
    path: PathBuf,
}
impl IndexWrite {
    pub(crate) fn stage(root: &Path, lock: File, bytes: &[u8]) -> Result<Self> {
        let mut staged = tempfile::NamedTempFile::new_in(root)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;
        Ok(Self {
            _lock: lock,
            staged,
            path: root.join("index.json"),
        })
    }
    pub(crate) fn publish(self) -> Result<()> {
        self.staged.persist(self.path)?;
        Ok(())
    }
}

fn filename(root: &Path, key: &str, version: &str) -> Result<PathBuf> {
    ensure!(
        valid(key) && valid(version),
        "Invalid project or version ID"
    );
    Ok(if version == key {
        root.join(format!("{key}.fsproject"))
    } else {
        root.join(format!("{key}-{version}.fsproject"))
    })
}

fn unlocked(project: &Project) -> Result<()> {
    ensure!(
        categories::doc(project)["project"]
            .get("locked")
            .is_none_or(|v| v == false),
        "Project is locked"
    );
    Ok(())
}

fn date(p: &Project) -> String {
    p.date.chars().take(32).collect()
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
impl Version {
    fn new(id: String, p: &Project) -> Self {
        Self {
            id,
            saved_at: now(),
            count: p.shows.len(),
            date: date(p),
        }
    }
    fn read(&self, root: &Path, key: &str) -> Result<Project> {
        let path = filename(root, key, &self.id)?;
        let file = regular(&path, false)?.context("Project version unavailable")?;
        let len = file.metadata()?.len();
        ensure!(len <= MAX_PROJECT, "Project exceeds 256 MiB");
        let mut limited = file.take(MAX_PROJECT + 1);
        let mut p: Project = if len <= 16 * 1024 * 1024 {
            let mut bytes = Vec::with_capacity(len as usize);
            limited.read_to_end(&mut bytes)?;
            serde_json::from_slice(&bytes)?
        } else {
            serde_json::from_reader(BufReader::with_capacity(65536, &mut limited))?
        };
        ensure!(
            limited.limit() > 0 && p.shows.len() == self.count && date(&p) == self.date,
            "Project version disagrees with index"
        );
        p.media.retain(|v| local_file(v));
        p.audio.retain(|v| local_file(v));
        p.cols = p.cols.clamp(1, 8);
        for show in &mut p.shows {
            Arc::make_mut(show).compile()?;
        }
        Ok(p)
    }
}

impl Item {
    fn current(&self, key: &str) -> Result<Version> {
        Ok(Version {
            id: self.head.as_deref().unwrap_or(key).to_owned(),
            saved_at: self.saved_at,
            date: self.date.clone(),
            count: self.count.context("Choose a project")?,
        })
    }
    fn promote(&mut self, key: &str, next: Version) -> Result<()> {
        let old = self.current(key)?;
        self.versions.insert(0, old);
        self.head = (next.id != key).then_some(next.id);
        self.saved_at = next.saved_at;
        self.date = next.date;
        self.count = Some(next.count);
        Ok(())
    }
    fn validate(&self, key: &str, ids: &mut HashSet<String>) -> Result<()> {
        if self.count.is_none() {
            ensure!(
                self.date.is_empty()
                    && self.head.is_none()
                    && self.versions.is_empty()
                    && !self.archived
                    && !self.template
                    && self.saved_at == 0
                    && self.opens == 0
                    && self.last_opened == 0,
                "Folder contains project metadata"
            );
            return Ok(());
        }
        ensure!(
            (0..=MAX_TIME).contains(&self.last_opened)
                && (self.opens == 0) == (self.last_opened == 0),
            "Invalid recent project data"
        );
        ensure!(
            self.versions.len() <= MAX_VERSIONS,
            "Project has reached its version limit. Save a new copy"
        );
        let current = self.current(key)?;
        ensure!(self.head.as_deref() != Some(key), "Ambiguous project head");
        let mut original = false;
        for v in std::iter::once(&current).chain(&self.versions) {
            ensure!(
                valid(&v.id)
                    && (1..=MAX_PROJECT as usize / 8).contains(&v.count)
                    && v.date.chars().count() <= 32
                    && (0..=MAX_TIME).contains(&v.saved_at),
                "Invalid project version"
            );
            if v.id == key {
                ensure!(!original, "Duplicate original version");
                original = true;
            } else {
                ensure!(
                    v.saved_at > 0 && ids.insert(v.id.to_ascii_lowercase()),
                    "Duplicate or invalid version ID"
                );
            }
        }
        ensure!(original, "Missing original project version");
        Ok(())
    }
}

impl Shelf {
    pub(super) fn read(root: &Path) -> Result<Self> {
        if !directory(root, false)? {
            return Ok(Self::default());
        }
        let Some(file) = regular(&root.join("index.json"), false)? else {
            return Ok(Self::default());
        };
        let mut data = vec![];
        file.take(MAX_INDEX + 1).read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= MAX_INDEX, "Project list exceeds 8 MiB");
        let shelf: Self = serde_json::from_slice(&data)?;
        shelf.validate()?;
        Ok(shelf)
    }
    fn validate(&self) -> Result<()> {
        ensure!(self.items.len() <= 20000, "Too many projects and folders");
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for (key, item) in &self.items {
            ensure!(
                valid(key) && ids.insert(key.to_ascii_lowercase()),
                "Invalid or duplicate project identifier"
            );
            ensure!(
                label(&item.name)? == item.name
                    && names.insert((&item.parent, item.name.to_lowercase())),
                "A project or folder with this name already exists here"
            );
            item.validate(key, &mut ids)?;
            let mut parent = &item.parent;
            let mut depth = 0;
            while !parent.is_empty() {
                depth += 1;
                ensure!(
                    depth <= MAX_DEPTH && parent != key,
                    "Folder cycle or more than 24 nested folders"
                );
                parent = &self
                    .items
                    .get(parent)
                    .filter(|i| i.count.is_none())
                    .context("Missing parent folder")?
                    .parent;
            }
        }
        Ok(())
    }
    pub(super) fn contents(&self, parent: &str) -> Vec<(&String, &Item)> {
        let mut items = self
            .items
            .iter()
            .filter(|(_, i)| i.parent == parent)
            .collect::<Vec<_>>();
        items.sort_by_cached_key(|(_, i)| (i.count.is_some(), i.name.to_lowercase()));
        items
    }
    pub(super) fn recent(&self) -> Vec<(&String, &Item)> {
        let mut rows = self
            .items
            .iter()
            .filter(|(_, i)| i.count.is_some() && !i.archived && i.opens > 0)
            .collect::<Vec<_>>();
        rows.sort_by_key(|(_, i)| std::cmp::Reverse(i.last_opened));
        rows
    }
    pub(super) fn path(&self, key: &str) -> String {
        let mut names = vec![];
        let mut cur = key;
        while let Some(item) = self.items.get(cur) {
            names.push(item.name.as_str());
            cur = &item.parent;
        }
        names.reverse();
        names.join("  /  ")
    }
    fn project_mut(&mut self, key: &str) -> Result<&mut Item> {
        self.items
            .get_mut(key)
            .filter(|v| v.count.is_some())
            .context("Choose a project")
    }
    fn load(&self, root: &Path, key: &str, version: Option<&str>) -> Result<Project> {
        let item = self.items.get(key).context("Missing project")?;
        let head = item.current(key)?;
        let selected = match version {
            Some(v) => item
                .versions
                .iter()
                .find(|i| i.id == v)
                .context("Choose a previous version")?,
            None => &head,
        };
        let mut p = selected.read(root, key)?;
        p.name = item.name.clone();
        let missing_id = categories::doc(&p)["project"]["id"].is_null();
        let manifest = categories::manifest(&mut p)?;
        if missing_id {
            manifest["project"]["id"] = json!(key);
        }
        manifest["parentFolder"] =
            json!(self.items.get(&item.parent).map_or("", |v| v.name.as_str()));
        manifest["project"]["parent"] = json!("/");
        // Two saved copies can share an upstream project ID. Keep their
        // local identity outside the exported FreeShow manifest.
        Arc::make_mut(p.interchange_data.as_mut().unwrap())["shelfId"] = json!(key);
        Ok(p)
    }
    fn fresh(&self, root: &Path) -> Result<()> {
        ensure!(
            Self::read(root)? == *self,
            "Project list has changed. Reload before editing"
        );
        Ok(())
    }
    pub(super) fn open(&self, root: &Path, key: &str) -> Result<Project> {
        self.fresh(root)?;
        self.load(root, key, None)
    }
    pub(super) fn open_version(&self, root: &Path, key: &str, version_id: &str) -> Result<Project> {
        self.fresh(root)?;
        self.load(root, key, Some(version_id))
    }
    pub(super) fn update(self, root: &Path, change: Change) -> Result<Self> {
        let (next, write) = self.stage(root, change)?;
        write.publish()?;
        Ok(next)
    }
    pub(super) fn check_archive(&self, root: &Path, key: &str, on: bool) -> Result<()> {
        let item = self.items.get(key).context("Choose a project")?;
        ensure!(
            item.count.is_some() && item.archived != on,
            "Project state changed"
        );
        let p = self.open(root, key)?;
        unlocked(&p)?;
        ensure!(
            categories::doc(&p)["project"]
                .get("private")
                .is_none_or(|v| v == false),
            "Project is private"
        );
        Ok(())
    }
    pub(super) fn stage_archive(
        self,
        root: &Path,
        key: String,
        on: bool,
    ) -> Result<(Self, IndexWrite)> {
        self.check_archive(root, &key, on)?;
        self.stage(root, Change::Archive(key, on))
    }
    fn stage(mut self, root: &Path, change: Change) -> Result<(Self, IndexWrite)> {
        directory(root, true)?;
        let lock = lock_index(root)?;
        self.fresh(root)?;
        // A duplicate creates a new project identity, never another pointer
        // into the source's immutable version chain.
        let change = match change {
            Change::Duplicate { key, parent, name } => {
                let mut copy = self.load(root, &key, None)?;
                let info = &mut categories::manifest(&mut copy)?["project"];
                // Resolve the new identity from the duplicate's shelf key.
                info["id"] = V::Null;
                info["created"] = json!(now());
                Change::Add {
                    parent,
                    name,
                    project: Some(copy),
                }
            }
            other => other,
        };
        let mut snapshot = None;
        match change {
            Change::Duplicate { .. } => unreachable!(),
            Change::Add {
                parent,
                name,
                project,
            } => {
                let key = id();
                ensure!(!self.items.contains_key(&key), "Project ID collision");
                let mut item = Item {
                    parent,
                    name: label(&name)?,
                    ..Default::default()
                };
                if let Some(p) = project {
                    let v = Version::new(key.clone(), &p);
                    item.saved_at = v.saved_at;
                    item.date = v.date;
                    item.count = Some(v.count);
                    snapshot = Some((key.clone(), p));
                }
                self.items.insert(key, item);
            }
            Change::Rename(key, name) => {
                self.items
                    .get_mut(&key)
                    .context("Missing project or folder")?
                    .name = label(&name)?;
            }
            Change::Move(key, parent) => {
                self.items
                    .get_mut(&key)
                    .context("Missing project or folder")?
                    .parent = parent;
            }
            Change::Empty(key) => {
                ensure!(
                    self.items.get(&key).is_some_and(|v| v.count.is_none())
                        && !self.items.values().any(|v| v.parent == key),
                    "Only empty folders can be removed"
                );
                self.items.remove(&key);
            }
            Change::Archive(key, state) => self.project_mut(&key)?.archived = state,
            Change::Template(key, state) => self.project_mut(&key)?.template = state,
            Change::Opened(key) => {
                // Keep a total order even for a same-millisecond double open
                // or a local clock adjustment.
                let last = self
                    .items
                    .values()
                    .map(|v| v.last_opened)
                    .max()
                    .unwrap_or(0);
                let item = self.project_mut(&key)?;
                item.last_opened = now().max(last + 1);
                item.opens = item
                    .opens
                    .checked_add(1)
                    .context("Project open count overflow")?;
            }
            Change::Update(key, mut p) => {
                let item = self.project_mut(&key)?;
                ensure!(!item.archived, "Unarchive this project before updating");
                {
                    let old = item.current(&key)?.read(root, &key)?;
                    unlocked(&old)?;
                    // A content update must not reassign the target's local
                    // API identity, even when copying a different service.
                    let existing = &categories::doc(&old)["project"]["id"];
                    categories::manifest(&mut p)?["project"]["id"] = if existing.is_null() {
                        json!(&key)
                    } else {
                        existing.clone()
                    };
                }
                item.promote(&key, Version::new(id(), &p))?;
                snapshot = Some((key, p));
            }
            Change::Restore(key, version) => {
                // Validate the chosen snapshot before changing the head.
                // A damaged or missing head does not prevent recovery.
                self.load(root, &key, Some(&version))?;
                let item = self.project_mut(&key)?;
                ensure!(!item.archived, "Unarchive this project before restoring");
                if let Ok(head) = item.current(&key)?.read(root, &key) {
                    unlocked(&head)?;
                }
                let index = item
                    .versions
                    .iter()
                    .position(|v| v.id == version)
                    .context("Missing project version")?;
                let selected = item.versions.remove(index);
                item.promote(&key, selected)?;
            }
        }
        self.revision = self
            .revision
            .checked_add(1)
            .context("Project revision overflow")?;
        self.validate()?;
        let bytes = serde_json::to_vec(&self)?;
        ensure!(
            bytes.len() as u64 <= MAX_INDEX,
            "Project list exceeds 8 MiB"
        );
        if let Some((key, mut p)) = snapshot {
            let item = &self.items[&key];
            p.name = item.name.clone();
            ensure!(
                p.shows.iter().all(|s| !s.cues.is_empty()),
                "Project contains an empty show"
            );
            if categories::doc(&p)["project"]["id"].is_null() {
                categories::manifest(&mut p)?["project"]["id"] = json!(&key);
            }
            let v = item.current(&key)?;
            write_snapshot(root, &filename(root, &key, &v.id)?, &p)?;
        }
        let write = IndexWrite::stage(root, lock, &bytes)?;
        Ok((self, write))
    }
}

// Enforce the budget while streaming rather than filling the disk before
// checking the length. A failed index publish cannot erase an older copy.
fn write_snapshot(root: &Path, dest: &Path, p: &Project) -> Result<()> {
    struct Bounded<'a>(&'a mut File, u64);
    impl Write for Bounded<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.len() as u64 > self.1 {
                return Err(io::Error::other("Project exceeds 256 MiB"));
            }
            let n = self.0.write(buf)?;
            self.1 -= n as u64;
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    {
        let mut writer = BufWriter::new(Bounded(tmp.as_file_mut(), MAX_PROJECT));
        serde_json::to_writer(&mut writer, p)?;
        writer.flush()?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dest)?;
    #[cfg(unix)]
    File::open(root)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(note: &str) -> Project {
        Project {
            agenda: note.into(),
            ..Project::empty()
        }
    }
    fn add(name: &str, project: Option<Project>) -> Change {
        Change::Add {
            parent: String::new(),
            name: name.into(),
            project,
        }
    }
    fn first(root: &Path) -> (Shelf, String) {
        let shelf = Shelf::default()
            .update(root, add("First", Some(project("A"))))
            .unwrap();
        let key = shelf.contents("")[0].0.clone();
        (shelf, key)
    }
    fn index(root: &Path) -> Vec<u8> {
        fs::read(root.join("index.json")).unwrap()
    }
    fn expect_unchanged(root: &Path, shelf: &Shelf, changes: impl IntoIterator<Item = Change>) {
        let original = index(root);
        for change in changes {
            assert!(shelf.clone().update(root, change).is_err());
            assert_eq!(index(root), original);
        }
    }
    #[test]
    fn legacy_index_updates_and_recovers_without_replacing_any_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let key = id();
        let p = project("Legacy");
        let path = root.join(format!("{key}.fsproject"));
        let bytes = serde_json::to_vec(&p).unwrap();
        fs::write(&path, &bytes).unwrap();
        let old = json!({"revision":7,"items":{(key.clone()):{"name":"Original","parent":"","count":1,"date":p.date}}});
        fs::write(root.join("index.json"), serde_json::to_vec(&old).unwrap()).unwrap();
        let s = Shelf::read(root).unwrap();
        let copy = s.open(root, &key).unwrap();
        assert_eq!(copy.agenda, "Legacy");
        assert_eq!(categories::doc(&copy)["project"]["id"], key);
        assert_eq!(copy.shows[0].key, p.shows[0].key);
        let s = s
            .update(root, Change::Update(key.clone(), project("Second")))
            .unwrap();
        assert_eq!(s.items[&key].versions[0].saved_at, 0);
        let second = s.items[&key].head.clone().unwrap();
        let second_path = filename(root, &key, &second).unwrap();
        let second_bytes = fs::read(&second_path).unwrap();
        let s = s
            .update(root, Change::Update(key.clone(), Project::example()))
            .unwrap();
        let third = s.items[&key].head.clone().unwrap();
        assert_eq!(s.items[&key].count, Some(5));
        assert_eq!(s.items[&key].versions[0].id, second);
        let before = index(root);
        assert_eq!(
            s.open_version(root, &key, &second).unwrap().agenda,
            "Second"
        );
        assert_eq!(index(root), before);
        assert!(s.open_version(root, &key, &third).is_err());
        let s = s
            .update(root, Change::Restore(key.clone(), key.clone()))
            .unwrap();
        assert_eq!(s.open(root, &key).unwrap().agenda, "Legacy");
        assert_eq!(s.items[&key].versions[0].id, third);
        assert_eq!(s.items[&key].count, Some(1));
        let s = s
            .update(root, Change::Restore(key.clone(), second))
            .unwrap();
        assert_eq!(s.open(root, &key).unwrap().agenda, "Second");
        assert_eq!(s.items[&key].versions.len(), 2);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&second_path).unwrap(), second_bytes);
        assert!(write_snapshot(root, &path, &project("Collision")).is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn archived_projects_leave_recent_and_copies_keep_show_links_but_no_history() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (s, a) = first(root);
        let s = s
            .update(root, Change::Update(a.clone(), Project::example()))
            .unwrap()
            .update(root, Change::Template(a.clone(), true))
            .unwrap()
            .update(root, Change::Opened(a.clone()))
            .unwrap();
        let s = s
            .update(
                root,
                Change::Duplicate {
                    key: a.clone(),
                    name: "Second".into(),
                    parent: String::new(),
                },
            )
            .unwrap();
        let b = s.contents("")[1].0.clone();
        let copy = s.open(root, &b).unwrap();
        let original = s.open(root, &a).unwrap();
        assert_eq!(copy.name, "Second");
        assert_eq!(copy.shows[1].key, original.shows[1].key);
        assert_ne!(
            categories::doc(&copy)["project"]["id"],
            categories::doc(&original)["project"]["id"]
        );
        assert!(s.items[&b].versions.is_empty() && !s.items[&b].template && s.items[&b].opens == 0);
        assert_eq!(s.recent().len(), 1);
        let s = s.update(root, Change::Opened(b.clone())).unwrap();
        assert_eq!(s.recent()[0].0, &b);
        let s = s.update(root, Change::Opened(a.clone())).unwrap();
        assert_eq!(s.recent()[0].0, &a);
        assert_eq!(s.items[&a].opens, 2);
        assert!(s.items[&a].last_opened > s.items[&b].last_opened);
        let s = s.update(root, Change::Archive(a.clone(), true)).unwrap();
        assert_eq!(s.recent().len(), 1);
        assert_eq!(s.recent()[0].0, &b);
        assert!(s.items[&a].archived && s.items[&a].template);
        expect_unchanged(
            root,
            &s,
            [
                Change::Update(a.clone(), project("Invalid")),
                Change::Restore(a.clone(), a.clone()),
                Change::Restore(b.clone(), a.clone()),
                Change::Duplicate {
                    key: a.clone(),
                    parent: String::new(),
                    name: "SECOND".into(),
                },
            ],
        );
        s.update(root, Change::Archive(a.clone(), false))
            .unwrap()
            .update(root, Change::Template(a.clone(), false))
            .unwrap()
            .update(root, Change::Update(b.clone(), project("Edited copy")))
            .unwrap();
        let s = Shelf::read(root).unwrap();
        assert_eq!(s.recent()[0].0, &a);
        assert!(!s.items[&a].template);
        let updated = s.open(root, &b).unwrap();
        assert_eq!(updated.agenda, "Edited copy");
        assert_eq!(
            categories::doc(&updated)["project"]["id"],
            categories::doc(&copy)["project"]["id"]
        );
        assert_eq!(s.open(root, &a).unwrap().agenda, original.agenda);
    }

    #[test]
    fn project_changes_reject_folders_and_stale_or_busy_views() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (s, a) = first(root);
        let stale = s.clone();
        let s = s.update(root, add("Folder", None)).unwrap();
        let f = s.contents("")[0].0.clone();
        assert!(stale.open(root, &a).is_err());
        expect_unchanged(
            root,
            &stale,
            [
                Change::Opened(a.clone()),
                Change::Update(a.clone(), project("stale")),
            ],
        );
        expect_unchanged(
            root,
            &s,
            [
                Change::Opened(f.clone()),
                Change::Template(f.clone(), true),
                Change::Archive(f.clone(), true),
                Change::Update(f.clone(), project("bad")),
                Change::Duplicate {
                    key: f.clone(),
                    parent: String::new(),
                    name: "New".into(),
                },
                Change::Restore(f.clone(), a.clone()),
                Change::Move(f.clone(), a.clone()),
                Change::Duplicate {
                    key: a.clone(),
                    parent: a.clone(),
                    name: "Nested".into(),
                },
            ],
        );
        let lock = regular(&root.join(".lock"), true).unwrap().unwrap();
        lock.try_lock().unwrap();
        expect_unchanged(
            root,
            &s,
            [Change::Opened(a.clone()), Change::Archive(a.clone(), true)],
        );
        drop(lock);
        let mut locked = project("locked");
        categories::manifest(&mut locked).unwrap()["project"]["locked"] = json!(true);
        let s = s.update(root, Change::Update(a.clone(), locked)).unwrap();
        expect_unchanged(
            root,
            &s,
            [
                Change::Restore(a.clone(), a.clone()),
                Change::Update(a.clone(), project("replace")),
            ],
        );
    }

    #[test]
    fn damaged_copy_can_be_recovered_and_cannot_replace_a_good_head() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (s, key) = first(root);
        let s = s
            .update(root, Change::Update(key.clone(), project("B")))
            .unwrap();
        let head = s.items[&key].head.clone().unwrap();
        let path = filename(root, &key, &head).unwrap();
        fs::write(&path, b"invalid project").unwrap();
        assert!(s.open(root, &key).is_err());
        let s = s
            .update(root, Change::Restore(key.clone(), key.clone()))
            .unwrap();
        assert_eq!(s.open(root, &key).unwrap().agenda, "A");
        expect_unchanged(
            root,
            &s,
            [
                Change::Restore(key.clone(), head.clone()),
                Change::Restore(key.clone(), "../bad".into()),
            ],
        );
        assert_eq!(fs::read(path).unwrap(), b"invalid project");
    }
    #[test]
    fn ambiguous_owners_and_invalid_version_or_folder_indexes_are_rejected() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (s, a) = first(root);
        let s = s
            .update(root, Change::Update(a.clone(), project("new")))
            .unwrap()
            .update(root, add("Folder", None))
            .unwrap();
        let f = s.contents("")[0].0.clone();
        let source: V = serde_json::from_slice(&index(root)).unwrap();
        let path = root.join("index.json");
        let check = |invalid: &V| {
            fs::write(&path, serde_json::to_vec(invalid).unwrap()).unwrap();
            assert!(Shelf::read(root).is_err());
        };
        for (field, value) in [
            ("head", json!("../escape")),
            ("head", json!(f)),
            ("versions", json!([])),
            (
                "versions",
                json!([
                    source["items"][&a]["versions"][0],
                    source["items"][&a]["versions"][0]
                ]),
            ),
            ("parent", json!(a)),
            ("opens", json!(4)),
            ("count", json!(0)),
            ("unrecognized", json!(true)),
        ] {
            let mut invalid = source.clone();
            invalid["items"][&a][field] = value;
            check(&invalid);
        }
        for field in ["archived", "template"] {
            let mut invalid = source.clone();
            invalid["items"][&f][field] = json!(true);
            check(&invalid);
        }
        let mut invalid = source.clone();
        invalid["items"][&f]
            .as_object_mut()
            .unwrap()
            .remove("count");
        check(&invalid);
        let mut invalid = source.clone();
        invalid["items"][&a]["versions"][0]["id"] = json!("../../../other");
        check(&invalid);
        let duplicate = format!(
            r#"{{"revision":1,"items":{{"{f}":{0},"{f}":{0}}}}}"#,
            source["items"][&f]
        );
        fs::write(&path, duplicate).unwrap();
        assert!(Shelf::read(root).is_err());
        // A change made outside the app can retain the same revision.
        let mut unexpected = source;
        unexpected["items"][&a]["name"] = json!("Different");
        fs::write(&path, serde_json::to_vec(&unexpected).unwrap()).unwrap();
        expect_unchanged(root, &s, [Change::Opened(a)]);
    }

    #[cfg(unix)]
    #[test]
    fn linked_root_index_lock_and_history_files_are_never_followed() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("shelf");
        let (s, a) = first(&root);
        let other = d.path().join("other");
        symlink(&root, &other).unwrap();
        assert!(Shelf::read(&other).is_err());
        assert!(s.clone().update(&other, Change::Opened(a.clone())).is_err());
        let s = s
            .update(&root, Change::Update(a.clone(), project("second")))
            .unwrap();
        for filename in [
            format!("{a}.fsproject"),
            ".lock".into(),
            "index.json".into(),
        ] {
            let from = root.join(&filename);
            let outside = d.path().join(&filename);
            fs::rename(&from, &outside).unwrap();
            symlink(&outside, &from).unwrap();
            if filename.ends_with("fsproject") {
                assert!(s.open_version(&root, &a, &a).is_err());
                expect_unchanged(&root, &s, [Change::Restore(a.clone(), a.clone())]);
            } else {
                expect_unchanged(&root, &s, [Change::Opened(a.clone())]);
            }
        }
    }
}
