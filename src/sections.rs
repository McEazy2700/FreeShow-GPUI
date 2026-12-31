//! The position of a section is attached to its first show, so dragging a
//! service item can move the heading without changing any output cue IDs.
use crate::{
    Arc, Context, Desk, Field, Project, Result, V, Window, color, ensure, field, id, json, string,
};
use std::collections::HashSet;

pub enum Row {
    Section {
        index: usize,
        name: String,
        background: u32,
        closed: bool,
    },
    Show(usize),
}

pub struct List {
    pub rows: Vec<Row>,
    closed: HashSet<String>,
    pub name: Field,
}
impl List {
    pub fn new(project: &Project, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let mut list = Self {
            rows: vec![],
            closed: HashSet::new(),
            name: field("", "Section title", 1, w, cx),
        };
        list.refresh(project);
        list
    }
    pub fn refresh(&mut self, p: &Project) {
        self.rows.clear();
        let mut closed = false;
        for (i, show) in p.shows.iter().enumerate() {
            for section in p.prefix(&show.key) {
                if section["type"] != "section" {
                    continue;
                }
                closed = self.closed.contains(&show.key);
                self.rows.push(Row::Section {
                    index: i,
                    name: string(&section["name"]).into(),
                    background: color(string(&section["color"]), 0x242832),
                    closed,
                });
            }
            if !closed {
                self.rows.push(Row::Show(i));
            }
        }
    }
    pub fn toggle(&mut self, p: &Project, i: usize) {
        if let Some(show) = p.shows.get(i) {
            if !self.closed.remove(&show.key) {
                self.closed.insert(show.key.clone());
            }
            self.refresh(p);
        }
    }
}
impl Project {
    fn prefix(&self, key: &str) -> &[V] {
        self.interchange_data
            .as_ref()
            .and_then(|data| data["entries"][key]["before"].as_array())
            .map_or(&[], Vec::as_slice)
    }
    pub fn section(&self, i: usize) -> Option<&str> {
        self.prefix(&self.shows.get(i)?.key)
            .iter()
            .rev()
            .find(|v| v["type"] == "section")?["name"]
            .as_str()
    }
    pub fn set_section(&mut self, i: usize, name: Option<&str>) -> Result<()> {
        let Some(show) = self.shows.get(i) else {
            anyhow::bail!("Select a show first")
        };
        let store = Arc::make_mut(
            self.interchange_data
                .get_or_insert_with(|| Arc::new(json!({}))),
        );
        ensure!(
            store["manifest"]["project"]["sectionsLocked"] != true,
            "Sections are locked"
        );
        ensure!(
            store.is_object() && (store["entries"].is_null() || store["entries"].is_object()),
            "Invalid project metadata"
        );
        let slot = &mut store["entries"][&show.key];
        ensure!(slot.is_null() || slot.is_object(), "Invalid show metadata");
        let prefix = &mut slot["before"];
        if prefix.is_null() {
            *prefix = json!([]);
        }
        let Some(prefix) = prefix.as_array_mut() else {
            anyhow::bail!("Invalid section metadata")
        };
        let pos = prefix.iter().rposition(|v| v["type"] == "section");
        if let Some(name) = name {
            let name = name.trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 180,
                "Use a section title of 1–180 characters"
            );
            if let Some(pos) = pos {
                prefix[pos]["name"] = json!(name);
            } else {
                prefix.push(json!({"id":id(),"type":"section","name":name}));
            }
        } else {
            let Some(pos) = pos else {
                anyhow::bail!("Select the first show in the section")
            };
            prefix.remove(pos);
        }
        Ok(())
    }
    // Preserve headers and unsupported items in place when deleting their
    // following show. Move these references to the next visible entry.
    pub fn detach_show(&mut self, i: usize) -> Result<()> {
        ensure!(
            i < self.shows.len() && self.shows.len() > 1,
            "Keep at least one show"
        );
        let key = &self.shows[i].key;
        if !self.prefix(key).is_empty() {
            let store = Arc::make_mut(self.interchange_data.as_mut().unwrap());
            let mut before = store["entries"][key]["before"].take();
            let target = if let Some(next) = self.shows.get(i + 1) {
                let slot = &mut store["entries"][&next.key];
                ensure!(slot.is_null() || slot.is_object(), "Invalid project item");
                &mut slot["before"]
            } else {
                &mut store["after"]
            };
            if let Some(extra) = target.as_array_mut() {
                before.as_array_mut().unwrap().append(extra);
            }
            *target = before;
        }
        self.shows.remove(i);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sections_survive_deletion_undo_and_export() {
        let mut p = Project::example();
        p.set_section(0, Some("Opening")).unwrap();
        let saved = p.clone();
        p.set_section(0, Some("Welcome")).unwrap();
        p.detach_show(0).unwrap();
        assert_eq!(saved.section(0), Some("Opening"));
        assert_eq!(p.section(0), Some("Welcome"));
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), p.interchange().unwrap()).unwrap();
        let mut read = Project::from_export(file.path()).unwrap();
        assert_eq!(read.section(0), Some("Welcome"));
        assert_eq!(read.shows.len(), p.shows.len());
        read.set_section(0, None).unwrap();
        assert_eq!(read.section(0), None);
        assert!(read.set_section(0, Some(" ")).is_err());
        Arc::make_mut(read.interchange_data.as_mut().unwrap())["manifest"]["project"]["sectionsLocked"] =
            json!(true);
        assert!(read.set_section(0, Some("New")).is_err());
    }
}
