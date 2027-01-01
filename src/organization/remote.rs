//! Read-only Project Home adapter. Incoming IDs resolve in the validated
//! index; no client-controlled path or previous version can be opened.
use super::{Project, Shelf, State, V, categories, json, label, shelf};
use std::path::Path;

pub(crate) fn shelf_id(p: &Project) -> Option<&str> {
    p.interchange_data
        .as_ref()?
        .get("shelfId")?
        .as_str()
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn new_service(name: &str, requested: Option<&str>) -> anyhow::Result<Project> {
    let mut p = Project::empty();
    p.name = label(name)?;
    let m = categories::manifest(&mut p)?;
    if let Some(key) = requested {
        m["project"]["id"] = json!(key);
    }
    Ok(p)
}

pub(crate) fn backup_folder(path: &Path) -> anyhow::Result<bool> {
    shelf::directory(path, true)
}

impl State {
    pub(crate) fn project_api_ready(&self) -> bool {
        !self.busy && !self.rail.visible
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Id(String),
    Index(usize),
    Name(String),
}

pub(crate) struct Index {
    shelf: Shelf,
    ordered: Vec<String>,
}
pub(crate) type Checked<T> = Result<T, &'static str>;
impl Index {
    pub(crate) fn read(root: &Path, expected: Option<u64>) -> Checked<Self> {
        let shelf = Shelf::read(root).map_err(|_| "Project Home unavailable")?;
        if expected.is_some_and(|v| v != shelf.revision) {
            return Err("Project Home changed. Refresh the shelf");
        }
        let mut ordered: Vec<_> = shelf
            .items
            .iter()
            .filter(|(_, i)| i.count.is_some() && !i.archived)
            .map(|(k, _)| k.clone())
            .collect();
        // Stable tie-breaker is the local key, including names repeated
        // under different folders. Listing and lookup share this order.
        ordered.sort_by_cached_key(|k| shelf.items[k].name.to_lowercase());
        Ok(Self { shelf, ordered })
    }
    pub(crate) fn revision(&self) -> u64 {
        self.shelf.revision
    }
    pub(crate) fn list(&self, offset: usize, limit: usize) -> Checked<V> {
        if offset > self.ordered.len() || !(1..=256).contains(&limit) {
            return Err("Invalid shelf page");
        }
        let rows=self.ordered.iter().enumerate().skip(offset).take(limit).map(|(i,key)|{
            let item=&self.shelf.items[key];
            let folder=self.shelf.items.get(&item.parent).map(|f|&f.name);
            json!({"id":key,"name":item.name,"index":i+1,"count":item.count,"folder":folder,"template":item.template})
        }).collect::<Vec<_>>();
        Ok(
            json!({"items":rows,"total":self.ordered.len(),"offset":offset,"shelfRevision":self.revision()}),
        )
    }
    fn resolve(&self, target: &Target) -> Checked<&str> {
        let key = match target {
            Target::Id(id) => self.ordered.iter().find(|k| *k == id),
            Target::Index(i) => self.ordered.get(*i),
            Target::Name(input) => {
                let name = input.trim().to_lowercase();
                let mut hits = self
                    .ordered
                    .iter()
                    .filter(|k| self.shelf.items[*k].name.to_lowercase() == name);
                let first = hits.next();
                if hits.next().is_some() {
                    return Err("Ambiguous project name. Use the shelf ID");
                }
                first
            }
        };
        key.map(String::as_str).ok_or("No matching saved project")
    }
    pub(crate) fn open(&self, root: &Path, target: &Target) -> Checked<Project> {
        let key = self.resolve(target)?;
        if !matches!(self.shelf.items[key].count, Some(1..=20_000)) {
            return Err("Saved project exceeds the remote row limit");
        }
        let p = self
            .shelf
            .open(root, key)
            .map_err(|_| "Saved project unavailable. Refresh the shelf")?;
        if p.shows.is_empty() || p.shows.len() > 20_000 || p.shows.iter().any(|s| s.cues.is_empty())
        {
            return Err("Saved project cannot be opened remotely");
        }
        // Loading a large document may have overlapped a local or second
        // operator's shelf update. Never install a superseded snapshot.
        if !Shelf::read(root).is_ok_and(|s| s == self.shelf) {
            return Err("Project Home changed. Refresh the shelf");
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organization::shelf::Change;
    use std::fs;

    fn add(s: Shelf, root: &Path, name: &str, parent: &str, project: bool) -> (Shelf, String) {
        let next = s
            .clone()
            .update(
                root,
                Change::Add {
                    parent: parent.into(),
                    name: name.into(),
                    project: project
                        .then(|| new_service("Shared", Some("same-upstream-id")).unwrap()),
                },
            )
            .unwrap();
        let id = next
            .items
            .keys()
            .find(|k| !s.items.contains_key(*k))
            .unwrap()
            .clone();
        (next, id)
    }

    #[test]
    fn active_identity_is_local_but_upstream_export_keeps_original_identifier() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (s, a) = add(Shelf::default(), root, "Été", "", true);
        let (_, b) = add(s, root, "Opening", "", true);
        let original = fs::read(root.join("index.json")).unwrap();
        let index = Index::read(root, None).unwrap();
        for key in [a, b] {
            let p = index.open(root, &Target::Id(key.clone())).unwrap();
            assert_eq!(shelf_id(&p), Some(key.as_str()));
            let doc: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
            assert_eq!(doc["project"]["id"], "same-upstream-id");
            assert!(doc.get("shelfId").is_none());
            let from_session: Project =
                serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
            assert_eq!(shelf_id(&from_session), Some(key.as_str()));
        }
        assert_eq!(fs::read(root.join("index.json")).unwrap(), original);
    }

    #[test]
    fn sorted_paginated_names_exclude_archives_and_folders_and_refuse_ambiguity() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (s, folder) = add(Shelf::default(), root, "Folder", "", false);
        let (s, a) = add(s, root, "Sunday", "", true);
        let (s, b) = add(s, root, "SUNDAY", &folder, true);
        let (s, c) = add(s, root, "Friday", "", true);
        let (s, d) = add(s, root, "Hidden", "", true);
        let s = s.update(root, Change::Archive(d.clone(), true)).unwrap();
        let index = Index::read(root, Some(s.revision)).unwrap();
        let rows = index.list(0, 2).unwrap();
        assert_eq!(rows["total"], 3);
        assert_eq!(rows["items"][0]["name"], "Friday");
        assert_eq!(rows["items"][0]["index"], 1);
        assert_eq!(index.resolve(&Target::Name(" FRIDAY ".into())).unwrap(), c);
        assert_eq!(index.resolve(&Target::Index(0)).unwrap(), c);
        let last = index.list(2, 1).unwrap();
        assert_eq!(last["items"][0]["index"], 3);
        assert_ne!(last["items"][0]["id"], rows["items"][1]["id"]);
        assert!(index.resolve(&Target::Name("SundaY".into())).is_err());
        for id in [folder, d, "../index.json".into(), "active".into()] {
            assert!(index.open(root, &Target::Id(id)).is_err());
        }
        assert_eq!(index.open(root, &Target::Id(b)).unwrap().name, "SUNDAY");
        assert!(index.list(4, 10).is_err());
        assert!(index.list(0, 257).is_err());
        s.update(root, Change::Rename(a.clone(), "Later".into()))
            .unwrap();
        assert!(Index::read(root, Some(index.revision())).is_err());
        assert!(index.open(root, &Target::Id(a)).is_err());
    }
}
