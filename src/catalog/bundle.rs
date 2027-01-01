//! Build the same project envelope as FreeShow's project exporter. Pull in only
//! the referenced definitions, never an entire settings file or access store.
use super::store::Book;
mod transfer;
use crate::{
    Project, Show,
    show::{id, string},
};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::Arc,
};
pub(crate) use transfer::insert_project_shows;

#[derive(Default)]
struct Dependencies {
    pending: VecDeque<(&'static str, String)>,
    seen: HashSet<(&'static str, String)>,
    names: HashSet<String>,
    missing: Vec<String>,
}
impl Dependencies {
    fn add(&mut self, table: &'static str, k: &str) {
        if k.is_empty() || k.len() > 1024 {
            return;
        }
        let pair = (table, k.to_owned());
        if self.seen.insert(pair.clone()) {
            self.pending.push_back(pair);
        }
    }
    fn collect(&mut self, v: &V) {
        match v {
            V::Object(o) => {
                for (k, v) in o {
                    match k.as_str() {
                        "overlayId" => self.add("overlays", string(v)),
                        "template" | "firstSlideTemplate" | "templateId" => {
                            self.add("templates", string(v))
                        }
                        "customAction" => self.add("actions", string(v)),
                        "overlays" | "effects" => {
                            let table = if k == "overlays" {
                                "overlays"
                            } else {
                                "effects"
                            };
                            for key in v.as_array().into_iter().flatten() {
                                self.add(table, string(key));
                            }
                        }
                        "slideActions" => {
                            for a in v.as_array().into_iter().flatten() {
                                self.add(
                                    "actions",
                                    string(
                                        a["actionValues"]["run_action"]
                                            .get("id")
                                            .unwrap_or(&a["id"]),
                                    ),
                                );
                            }
                        }
                        "value" => {
                            for part in string(v).split("{$").skip(1) {
                                if let Some((token, _)) = part.split_once('}')
                                    && token.len() <= 150
                                {
                                    self.names.insert(token.to_lowercase());
                                }
                            }
                        }
                        "src" | "path" | "backgroundImage" | "backgroundPath" => {
                            self.media(string(v))
                        }
                        _ => {}
                    }
                    self.collect(v);
                }
            }
            V::Array(a) => {
                for item in a {
                    self.collect(item)
                }
            }
            _ => {}
        }
    }
    fn media(&mut self, s: &str) {
        let path = Path::new(s);
        if !s.is_empty()
            && !s.contains("://")
            && self.missing.len() < 20
            && (!crate::show::local_file(path) || !path.is_file())
        {
            self.missing.push(format!(
                "Media • {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
    }
    fn include(&mut self, book: &Book, config: &V, out: &mut V) -> Result<()> {
        while let Some((kind, key)) = self.pending.pop_front() {
            ensure!(self.seen.len() <= 20_000, "Too many related assets");
            let source = if kind == "categories" {
                book.categories.get(&key)
            } else {
                config[kind].get(&key)
            };
            if let Some(value) = source {
                self.collect(value);
                out[kind][&key] = value.clone();
                if kind == "actions" {
                    tags(config, out, "action", "actionTags", &value["tags"]);
                }
            } else if self.missing.len() < 20 && kind != "actions" {
                self.missing.push(format!("Missing {kind} • {key}"));
            }
        }
        for (key, v) in config["variables"].as_object().into_iter().flatten() {
            let token = string(&v["name"]).trim().to_lowercase().replace(' ', "_");
            if self.names.contains(&token) {
                out["variables"][key] = v.clone();
                tags(config, out, "variable", "variableTags", &v["tags"]);
            }
        }
        Ok(())
    }
}
fn tags(config: &V, out: &mut V, collection: &str, field: &str, ids: &V) {
    for key in ids.as_array().into_iter().flatten().filter_map(V::as_str) {
        if let Some(tag) = config[field].get(key) {
            out["tags"][collection][key] = tag.clone();
        }
    }
}

pub(super) struct Selection {
    pub project: Project,
    pub notes: Vec<String>,
    pub service: bool,
}
impl Book {
    pub fn prepare(&self, service: bool, index: usize) -> Result<Selection> {
        let config = self.references()?;
        let mut deps = Dependencies::default();
        let mut out = json!({"shows":{},"parentFolder":""});
        let mut docs = vec![];
        if service {
            let plan = self.plans.get(index).context("Missing project")?;
            let mut info = config["projects"][&plan.key].clone();
            let entries = info["shows"].as_array().context("Missing project order")?;
            ensure!(entries.len() <= 20_000, "Service has too many entries");
            let lookup = self
                .entries
                .iter()
                .enumerate()
                .map(|(n, e)| (&e.key[..], n))
                .collect::<HashMap<_, _>>();
            let mut seen = HashSet::new();
            for entry in entries {
                let key = string(&entry["id"]);
                match string(&entry["type"]) {
                    "show" | "" => {
                        if seen.insert(key) {
                            let n = lookup
                                .get(key)
                                .with_context(|| format!("Service requires missing show {key}"))?;
                            docs.push(*n);
                        }
                    }
                    "overlay" => deps.add("overlays", key),
                    "effect" | "effects" => deps.add("effects", key),
                    "audio" | "video" | "image" | "pdf" | "ppt" => deps.media(key),
                    _ => {}
                }
            }
            out["parentFolder"] =
                json!(string(&config["folders"][string(&info["parent"])]["name"]));
            info["id"] = json!(plan.key);
            info["parent"] = json!("/");
            info.as_object_mut().unwrap().remove("sourcePath");
            out["project"] = info;
        } else {
            let e = self.entries.get(index).context("Missing show")?;
            docs.push(index);
            out["project"] = json!({"id":id(),"name":e.title,"parent":"/","shows":[{"type":"show","id":e.key,"name":e.title}]});
        }
        let mut budget = 64 * 1024 * 1024usize;
        for n in docs {
            let s = self.load(n)?;
            budget = budget
                .checked_sub(s.export()?.len())
                .context("Service exceeds 64 MiB")?;
            deps.add("categories", string(&s.data["category"]));
            deps.collect(&s.data);
            tags(
                &config,
                &mut out,
                "show",
                "globalTags",
                &s.data["quickAccess"]["tags"],
            );
            out["shows"][&s.key] = s.data;
        }
        deps.include(self, &config, &mut out)?;
        ensure!(
            serde_json::to_vec(&out)?.len() <= 64 * 1024 * 1024,
            "Service with assets exceeds 64 MiB"
        );
        let project = Project::from_data(out)?;
        if project.hidden_project_entries() > 0 {
            deps.missing.push(format!(
                "{} unsupported entries retained",
                project.hidden_project_entries()
            ));
        }
        Ok(Selection {
            project,
            notes: deps.missing,
            service,
        })
    }
}
fn merge(existing: &mut V, incoming: &V, label: &str) -> Result<()> {
    let Some(map) = incoming.as_object() else {
        return Ok(());
    };
    if existing.is_null() {
        *existing = json!({})
    }
    let o = existing
        .as_object_mut()
        .context("Invalid project metadata")?;
    for (k, v) in map {
        ensure!(
            o.get(k).is_none_or(|old| old == v),
            "Conflicting {label} ID {k}. Use a different project"
        );
        o.entry(k).or_insert_with(|| v.clone());
    }
    Ok(())
}
impl Selection {
    /// The caller publishes one transaction after checking for collisions.
    /// Never replace a live project's definitions merely because IDs coincide.
    pub fn append(&self, current: &Project) -> Result<Project> {
        ensure!(
            !self.service && self.project.shows.len() == 1,
            "Open this service separately"
        );
        let mut dst = current.clone();
        let source = &self.project;
        let mut incoming = json!({});
        source.write_overlays(&mut incoming)?;
        let mut active = json!({});
        current.write_overlays(&mut active)?;
        let present = active["overlays"]
            .as_object()
            .into_iter()
            .flat_map(|map| map.keys())
            .cloned()
            .collect::<HashSet<_>>();
        merge(&mut active["overlays"], &incoming["overlays"], "overlay")?;
        let mut unique = json!({});
        for (k, v) in incoming["overlays"].as_object().into_iter().flatten() {
            if !present.contains(k) {
                unique["overlays"][k] = v.clone();
            }
        }
        dst.read_overlays(&mut unique)?;
        let mut base=current.interchange_data.as_deref().cloned().unwrap_or_else(||json!({
            "manifest":{"project":{"id":id(),"parent":"/","created":chrono::Utc::now().timestamp_millis()},"parentFolder":""},
            "entries":{},"after":[],"hidden":0
        }));
        if base.is_object() && base["manifest"].is_null() {
            base["manifest"] = json!({"project":{"id":id(),"parent":"/","created":chrono::Utc::now().timestamp_millis()},"parentFolder":""});
        }
        ensure!(base["manifest"].is_object(), "Invalid project data");
        let meta = &source
            .interchange_data
            .as_deref()
            .context("No source metadata")?["manifest"];
        for key in [
            "actions",
            "templates",
            "effects",
            "variables",
            "categories",
            "overlays",
        ] {
            if meta[key].is_object() {
                merge(&mut base["manifest"][key], &meta[key], key)?;
            }
        }
        for tag in ["show", "media", "action", "variable"] {
            if meta["tags"][tag].is_object() {
                ensure!(
                    base["manifest"]["tags"].is_null() || base["manifest"]["tags"].is_object(),
                    "Invalid project tags"
                );
                merge(
                    &mut base["manifest"]["tags"][tag],
                    &meta["tags"][tag],
                    "tag",
                )?;
            }
        }
        dst.interchange_data = Some(Arc::new(base));
        let mut show = source.shows[0].clone();
        if current.shows.iter().any(|s| s.key == show.key) {
            Arc::make_mut(&mut show).key = id();
        }
        dst.shows.push(show);
        Ok(dst)
    }
    pub fn show(&self) -> &Show {
        &self.project.shows[0]
    }
}

impl Book {
    pub fn copy_show(&mut self, current: &Project, n: usize) -> Result<()> {
        let show = current.shows.get(n).context("Missing active show")?;
        let mut refs = self.references()?;
        let mut src = current
            .interchange_data
            .as_ref()
            .map(|v| v["manifest"].clone())
            .unwrap_or_else(|| json!({}));
        if src.is_null() {
            src = json!({});
        }
        ensure!(
            src.is_object() && self.extras.is_object(),
            "Invalid source metadata"
        );
        current.write_overlays(&mut src)?;
        let cat = string(&show.data["category"]);
        if !cat.is_empty() {
            let definition = src["categories"].get(cat);
            if let Some(existing) = self.categories.get(cat) {
                ensure!(
                    definition.is_none_or(|c| c == existing),
                    "Conflicting category definition"
                );
            } else {
                self.categories.insert(
                    cat.into(),
                    definition.cloned().unwrap_or_else(|| json!({"name":cat})),
                );
            }
        }
        for (key, kind) in [
            ("show", "globalTags"),
            ("variable", "variableTags"),
            ("action", "actionTags"),
        ] {
            src[kind] = src["tags"][key].clone();
        }
        let mut deps = Dependencies::default();
        let mut related = json!({});
        deps.collect(&show.data);
        deps.include(self, &src, &mut related)?;
        tags(
            &src,
            &mut related,
            "show",
            "globalTags",
            &show.data["quickAccess"]["tags"],
        );
        for (key, kind) in [
            ("show", "globalTags"),
            ("variable", "variableTags"),
            ("action", "actionTags"),
        ] {
            related[kind] = related["tags"][key].clone();
        }
        for kind in [
            "overlays",
            "templates",
            "actions",
            "effects",
            "variables",
            "globalTags",
            "variableTags",
            "actionTags",
        ] {
            if related[kind].is_object() {
                merge(&mut refs[kind], &related[kind], kind)?;
                merge(&mut self.extras[kind], &related[kind], kind)?;
            }
        }
        self.store(None, (**show).clone())?;
        Ok(())
    }
}
