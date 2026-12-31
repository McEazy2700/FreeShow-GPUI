//! A small index of virtual folders and immutable native project snapshots.
//! Display names never participate in filesystem paths. All edits compare the
//! revision under a file lock so another operator cannot silently lose edits.
use super::*;
use crate::show::save_json;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    path::Path,
};
const MAX_INDEX: u64 = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 24;
const MAX_PROJECT: u64 = 256 * 1024 * 1024;
#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Item {
    pub(super) name: String,
    pub(super) parent: String,
    pub(super) count: Option<usize>,
    pub(super) date: String,
}
#[derive(Serialize, Deserialize, Clone, Default)]
pub(super) struct Shelf {
    revision: u64,
    pub(super) items: BTreeMap<String, Item>,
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
}
impl Shelf {
    pub(super) fn read(root: &Path) -> Result<Self> {
        let path = root.join("index.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let mut data = vec![];
        File::open(path)?
            .take(MAX_INDEX + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() as u64 <= MAX_INDEX, "Project list exceeds 8 MiB");
        let shelf: Self = serde_json::from_slice(&data)?;
        shelf.validate()?;
        Ok(shelf)
    }
    fn validate(&self) -> Result<()> {
        ensure!(self.items.len() <= 20000, "Too many projects and folders");
        for (key, item) in &self.items {
            ensure!(valid(key), "Invalid project identifier");
            label(&item.name)?;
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
    pub(super) fn open(&self, root: &Path, key: &str) -> Result<Project> {
        ensure!(valid(key), "Invalid project ID");
        let item = self
            .items
            .get(key)
            .filter(|v| v.count.is_some())
            .context("Choose a project")?;
        let path = root.join(format!("{key}.fsproject"));
        let info = path.symlink_metadata()?;
        ensure!(
            info.is_file() && info.len() <= MAX_PROJECT,
            "Expected a project file up to 256 MiB"
        );
        let mut p = Project::read(&path)?;
        p.name = item.name.clone();
        let manifest = categories::manifest(&mut p)?;
        manifest["parentFolder"] =
            json!(self.items.get(&item.parent).map_or("", |v| v.name.as_str()));
        manifest["project"]["parent"] = json!("/");
        Ok(p)
    }
    pub(super) fn update(mut self, root: &Path, change: Change) -> Result<Self> {
        fs::create_dir_all(root)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join(".lock"))?;
        lock.try_lock().context("Project list is busy")?;
        ensure!(
            Self::read(root)?.revision == self.revision,
            "Project list has changed. Reload before editing"
        );
        let mut snapshot = None;
        let target = match change {
            Change::Add {
                parent,
                name,
                project,
            } => {
                let key = id();
                let name = label(&name)?;
                let date = project
                    .as_ref()
                    .map_or_else(String::new, |p| p.date.chars().take(32).collect());
                self.items.insert(
                    key.clone(),
                    Item {
                        parent,
                        name,
                        count: project.as_ref().map(|p| p.shows.len()),
                        date,
                    },
                );
                snapshot = project;
                Some(key)
            }
            Change::Rename(key, name) => {
                self.items
                    .get_mut(&key)
                    .context("Missing project or folder")?
                    .name = label(&name)?;
                Some(key)
            }
            Change::Move(key, parent) => {
                self.items
                    .get_mut(&key)
                    .context("Missing project or folder")?
                    .parent = parent;
                Some(key)
            }
            Change::Empty(key) => {
                ensure!(
                    self.items.get(&key).is_some_and(|v| v.count.is_none())
                        && !self.items.values().any(|v| v.parent == key),
                    "Only empty folders can be removed"
                );
                self.items.remove(&key);
                None
            }
        };
        self.revision = self
            .revision
            .checked_add(1)
            .context("Project revision overflow")?;
        self.validate()?;
        if let Some(key) = target {
            let item = &self.items[&key];
            let name = item.name.to_lowercase();
            ensure!(
                !self.items.iter().any(|(k, i)| k != &key
                    && i.parent == item.parent
                    && i.name.to_lowercase() == name),
                "A project or folder with this name already exists here"
            );
            if let Some(mut p) = snapshot {
                p.name = item.name.clone();
                let mut tmp = tempfile::NamedTempFile::new_in(root)?;
                {
                    use std::io::{BufWriter, Write};
                    let mut out = BufWriter::new(tmp.as_file_mut());
                    serde_json::to_writer(&mut out, &p)?;
                    out.flush()?;
                }
                ensure!(
                    tmp.as_file().metadata()?.len() <= MAX_PROJECT,
                    "Project exceeds 256 MiB"
                );
                tmp.as_file().sync_all()?;
                tmp.persist_noclobber(root.join(format!("{key}.fsproject")))?;
            }
        }
        ensure!(
            serde_json::to_vec(&self)?.len() as u64 <= MAX_INDEX,
            "Project list exceeds 8 MiB"
        );
        save_json(&root.join("index.json"), &self)?;
        Ok(self)
    }
}
