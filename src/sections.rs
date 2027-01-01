//! Project navigation and safe row editing. Document references move, while
//! section headings and opaque service entries remain in their original gaps.
use crate::{
    Arc, Context, Desk, Field, Project, Result, V, Window, color, ensure, field, id, json, string,
};
use gpui::{ScrollStrategy, UniformListScrollHandle};
use std::collections::{BTreeSet, HashSet};
#[cfg(test)]
mod checks;
mod model;
mod operator;
mod panel;
pub(crate) use model::{Change, locked, writable};
pub(crate) use operator::{Action, Token};

// The authenticated project API prepares a candidate on a worker, then
// validates its revision and lock state again before publishing it.
pub(crate) fn without_project_item(
    project: &Project,
    selected: usize,
    index: usize,
) -> Result<(Project, usize)> {
    let edit = model::prepare(project, selected, &[index], Change::Remove)?
        .ok_or_else(|| anyhow::anyhow!("Project row unavailable"))?;
    Ok((edit.project, edit.selected))
}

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
    pub scroll: UniformListScrollHandle,
    generation: u64,
    marks: BTreeSet<usize>,
    anchor: Option<usize>,
    confirm: bool,
}
impl List {
    pub fn new(project: &Project, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let mut list = Self {
            rows: vec![],
            closed: HashSet::new(),
            name: field("", "Section title", 1, w, cx),
            scroll: UniformListScrollHandle::new(),
            generation: 0,
            marks: Default::default(),
            anchor: None,
            confirm: false,
        };
        list.refresh(project);
        list
    }
    pub fn refresh(&mut self, p: &Project) {
        self.clear_marks();
        self.rows.clear();
        let mut closed = false;
        for (i, show) in p.shows.iter().enumerate() {
            for section in p.prefix(&show.key) {
                if section["type"] != "section" {
                    continue;
                }
                closed = self.closed.contains(&section_key(section, i));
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
        if let Some(key) = heading(p, i) {
            if !self.closed.remove(&key) {
                self.closed.insert(key);
            }
            self.refresh(p);
        }
    }
    // Selecting by search, controls, project open or Undo can put a show
    // inside a folded section. Open only that section and scroll its row.
    pub fn reveal(&mut self, p: &Project, i: usize) {
        let locate = |row: &Row| matches!(row,Row::Show(n) if *n==i);
        if i >= p.shows.len() {
            return;
        }
        let mut pos = self.rows.iter().position(locate);
        if pos.is_none() {
            if let Some(key) = (0..=i).rev().find_map(|j| heading(p, j)) {
                self.closed.remove(&key);
            }
            self.refresh(p);
            pos = self.rows.iter().position(locate);
        }
        if let Some(r) = pos {
            self.scroll.scroll_to_item(r, ScrollStrategy::Center);
        }
    }
}
fn section_key(section: &V, i: usize) -> String {
    section["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map_or_else(|| format!("index:{i}"), |id| format!("id:{id}"))
}
fn heading(p: &Project, i: usize) -> Option<String> {
    p.prefix(&p.shows.get(i)?.key)
        .iter()
        .rev()
        .find(|v| v["type"] == "section")
        .map(|v| section_key(v, i))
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
        model::editable(self, i)?;
        let Some(show) = self.shows.get(i) else {
            anyhow::bail!("Select a show first")
        };
        let store = Arc::make_mut(
            self.interchange_data
                .get_or_insert_with(|| Arc::new(json!({}))),
        );
        ensure!(
            store["manifest"]["project"]
                .get("sectionsLocked")
                .is_none_or(|v| v == false),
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
        if let Some(i) = pos {
            ensure!(
                prefix[i].get("locked").is_none_or(|v| v == false),
                "Section is locked"
            );
        }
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
        p = model::prepare(&p, 0, &[0], Change::Remove)
            .unwrap()
            .unwrap()
            .project;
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
