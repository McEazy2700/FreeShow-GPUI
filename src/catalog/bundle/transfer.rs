//! Copy selected occurrences into another service. The caller works on a
//! snapshot off the UI thread and publishes only the fully validated result.
//! Rows carry layout choices and opaque extension fields. Section headers,
//! hidden items and the project timeline belong to the source service.
use super::{Book, HashMap, HashSet, Project, Result, Show, V, ensure, id, json, string};
use crate::sections;
use anyhow::Context as _;
use std::{io, path::PathBuf, sync::Arc};

mod rewrite;
#[cfg(test)]
mod tests;

const MIB: usize = 1 << 20;
const MAX_ROWS: usize = 20_000;
const MAX_CUES: usize = 250_000;

struct Budget(usize);
impl io::Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("Size limit exceeded"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Budget {
    fn charge(&mut self, v: &impl serde::Serialize) -> Result<()> {
        serde_json::to_writer(self, v).context("Selected material exceeds 64 MiB")
    }
}

fn metadata(p: &Project) -> &V {
    p.interchange_data.as_deref().unwrap_or(&V::Null)
}
fn object(v: &V) -> Result<()> {
    ensure!(v.is_null() || v.is_object(), "Malformed project metadata");
    Ok(())
}
fn array(v: &V) -> Result<&[V]> {
    if v.is_null() {
        return Ok(&[]);
    }
    v.as_array()
        .map(Vec::as_slice)
        .context("Invalid project list")
}
fn normalized(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
}

type Lookup = HashMap<String, Option<String>>;
fn alias(map: &mut Lookup, original: &str, new: &str) {
    if !original.is_empty() {
        map.entry(original.into())
            .and_modify(|v| {
                if v.as_deref() != Some(new) {
                    *v = None;
                }
            })
            .or_insert_with(|| Some(new.into()));
    }
}
fn names(p: &Project) -> Result<Lookup> {
    let vars = &metadata(p)["manifest"]["variables"];
    object(vars)?;
    let mut output = Lookup::new();
    for (key, v) in vars.as_object().into_iter().flatten() {
        alias(&mut output, &normalized(string(&v["name"])), key);
    }
    Ok(output)
}

fn preflight(current: &Project, count: usize, before: Option<usize>) -> Result<usize> {
    sections::writable(current)?;
    let offset = before.unwrap_or(current.shows.len());
    ensure!(
        offset <= current.shows.len(),
        "The insertion point is unavailable"
    );
    ensure!(count > 0 && count <= MAX_ROWS, "Select 1–20,000 items");
    let meta = metadata(current);
    let mut total = current.shows.len() + count + array(&meta["after"])?.len();
    for slot in meta["entries"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, v)| v)
    {
        object(slot)?;
        total += array(&slot["before"])?.len();
    }
    ensure!(total <= MAX_ROWS, "The project would exceed 20,000 entries");
    for key in ["readOnly", "gpuiProtected"] {
        ensure!(
            meta["manifest"]["project"]
                .get(key)
                .is_none_or(|v| v == false),
            "Project is protected"
        );
    }
    Ok(offset)
}

impl Book {
    /// One bounded settings read per batch. Selecting one show many times
    /// still reads the compiled library document just once.
    pub(crate) fn insert_shows(
        &self,
        current: &Project,
        indices: &[usize],
        before: Option<usize>,
    ) -> Result<Project> {
        preflight(current, indices.len(), before)?;
        let mut source = Project {
            shows: vec![],
            ..Project::empty()
        };
        let mut positions = Vec::with_capacity(indices.len());
        let mut seen = HashMap::new();
        let mut bytes = Budget(64 * MIB);
        let mut cues = MAX_CUES;
        for &i in indices {
            let entry = self.entries.get(i).context("Missing library item")?;
            let index = if let Some(index) = seen.get(&i) {
                *index
            } else {
                let s = self
                    .load(i)
                    .with_context(|| format!("Cannot read {}", entry.title))?;
                bytes.charge(&s)?;
                cues = cues
                    .checked_sub(s.cues.len())
                    .context("Too many selected slides")?;
                let pos = source.shows.len();
                source.shows.push(Arc::new(s));
                seen.insert(i, pos);
                pos
            };
            positions.push(index);
        }
        let mut cfg = self.references()?;
        // Config/project records, local settings and unrelated definitions
        // never become part of the copied manifest.
        let mut manifest = json!({"categories":self.categories});
        for field in ["actions", "effects", "templates", "variables", "overlays"] {
            if let Some(doc) = cfg.get_mut(field) {
                manifest[field] = doc.take();
            }
        }
        for (field, table) in [
            ("globalTags", "show"),
            ("actionTags", "action"),
            ("variableTags", "variable"),
            ("mediaTags", "media"),
        ] {
            if let Some(doc) = cfg.get_mut(field) {
                manifest["tags"][table] = doc.take();
            }
        }
        let mut store = json!({});
        store["manifest"] = manifest;
        source.interchange_data = Some(Arc::new(store));
        insert_project_shows(current, &source, &positions, before)
    }
}

pub(crate) fn insert_project_shows(
    current: &Project,
    source: &Project,
    rows: &[usize],
    before: Option<usize>,
) -> Result<Project> {
    let offset = preflight(current, rows.len(), before)?;
    let from = metadata(source);
    object(from)?;
    object(&from["entries"])?;
    object(&from["manifest"])?;
    let mut used = HashSet::new();
    let mut documents = HashSet::new();
    let mut cues = MAX_CUES;
    for show in &current.shows {
        ensure!(
            !show.key.is_empty() && used.insert(show.key.as_str()),
            "Ambiguous project occurrence"
        );
        documents.insert(show.key.as_str());
        let entry = &metadata(current)["entries"][&show.key]["entry"];
        if let Some(id) = entry["id"].as_str() {
            documents.insert(id);
        }
        cues = cues
            .checked_sub(show.cues.len())
            .context("Too many existing slides")?;
    }
    let mut source_keys = HashSet::new();
    for s in &source.shows {
        ensure!(
            !s.key.is_empty() && source_keys.insert(s.key.as_str()),
            "Ambiguous source occurrence"
        );
    }
    let mut plan = Transfer::new(source, current)?;
    let mut occurrence_keys = Vec::with_capacity(rows.len());
    let mut document_keys = HashMap::<String, String>::new();
    for (i, &row) in rows.iter().enumerate() {
        let show = source.shows.get(row).context("Missing project item")?;
        cues = cues
            .checked_sub(show.cues.len())
            .context("The project would exceed 250,000 slides")?;
        let key = id();
        let slot = &from["entries"][&show.key];
        object(slot)?;
        let entry = &slot["entry"];
        object(entry)?;
        for field in ["id", "type"] {
            ensure!(
                entry.get(field).is_none_or(V::is_string),
                "Invalid project item {field}"
            );
        }
        let original = entry["id"].as_str().unwrap_or(&show.key);
        ensure!(!original.is_empty(), "Invalid source identifier");
        match string(&entry["type"]) {
            "" | "show" => {
                alias(&mut plan.show_ids, original, &key);
                document_keys.entry(original.into()).or_insert_with(|| {
                    if documents.contains(original)
                        || metadata(current)["manifest"]["shows"]
                            .get(original)
                            .is_some()
                    {
                        key.clone()
                    } else {
                        original.into()
                    }
                });
            }
            "audio" | "image" | "video" | "overlay" => {
                ensure!(entry["id"].is_string(), "Missing item reference")
            }
            kind => anyhow::bail!("Cannot copy project item type {kind}"),
        }
        alias(&mut plan.show_ids, &show.key, &key);
        plan.positions
            .entry(row)
            .and_modify(|index| *index = None)
            .or_insert(Some(offset + i));
        occurrence_keys.push(key);
    }

    let mut incoming = Vec::with_capacity(rows.len());
    for (&row, key) in rows.iter().zip(occurrence_keys) {
        let original = &source.shows[row];
        plan.budget.charge(original)?;
        let mut copy: Show = original.as_ref().clone();
        copy.key = key.clone();
        let slot = &from["entries"][&original.key];
        let mut record = json!({});
        for (k, v) in slot.as_object().into_iter().flatten() {
            if k != "before" {
                plan.budget.charge(v)?;
                record[k] = v.clone();
            }
        }
        if record["entry"].is_null() {
            record["entry"] = json!({"id":original.key,"type":"show","name":original.name(),"layout":original.layout()});
        }
        let entry = &mut record["entry"];
        entry
            .as_object_mut()
            .context("Malformed entry")?
            .remove("played");
        let raw = entry["id"].as_str().unwrap_or(&original.key).to_string();
        let kind = string(&entry["type"]);
        match kind {
            "" | "show" => {
                entry["id"] = json!(document_keys.get(&raw).context("Missing show document")?)
            }
            "overlay" => entry["id"] = json!(plan.link("overlays", &raw)?),
            _ => plan.media(&raw, kind)?,
        }
        plan.walk(entry)?;
        if let Some(category) = copy.data.get_mut("category") {
            plan.replace("categories", category)?;
        }
        plan.walk(&mut copy.data)?;
        copy.compile()
            .with_context(|| format!("Cannot compile {}", copy.name()))?;
        plan.store()["entries"][&key] = record;
        incoming.push(Arc::new(copy));
    }
    // The native operator uses occurrence keys, while .project reopens
    // the first occurrence under the document ID. Make these identical
    // for any explicitly referenced target, including a later selection.
    for key in std::mem::take(&mut plan.referenced_shows) {
        let entry = &mut plan.store()["entries"][&key]["entry"];
        ensure!(
            matches!(string(&entry["type"]), "show" | ""),
            "Cannot persist a show action targeting a standalone asset"
        );
        entry["id"] = json!(key);
    }
    plan.dst.shows.splice(offset..offset, incoming);
    serde_json::to_writer(Budget(256 * MIB), &plan.dst)
        .context("Combined project exceeds 256 MiB")?;
    Ok(plan.dst)
}

struct Transfer<'a> {
    source: &'a Project,
    dst: Project,
    budget: Budget,
    remaining: usize,
    show_ids: Lookup,
    referenced_shows: HashSet<String>,
    positions: HashMap<usize, Option<usize>>,
    src_names: Lookup,
    dst_names: Lookup,
    remapped: HashMap<(&'static str, String), String>,
    visiting: HashSet<(&'static str, String)>,
    media_paths: HashSet<PathBuf>,
    audio_paths: HashSet<PathBuf>,
}

impl<'a> Transfer<'a> {
    fn new(source: &'a Project, current: &Project) -> Result<Self> {
        let mut plan = Self {
            source,
            dst: current.clone(),
            budget: Budget(64 * MIB),
            remaining: 2_000_000,
            show_ids: HashMap::new(),
            referenced_shows: HashSet::new(),
            positions: HashMap::new(),
            src_names: names(source)?,
            dst_names: names(current)?,
            remapped: HashMap::new(),
            visiting: HashSet::new(),
            media_paths: current.media.iter().cloned().collect(),
            audio_paths: current.audio.iter().cloned().collect(),
        };
        let store = plan.store();
        if store["manifest"].is_null() {
            store["manifest"] = json!({"project":{"id":id(),"parent":"/","created":chrono::Utc::now().timestamp_millis()},"parentFolder":""});
        }
        ensure!(
            store["manifest"]["project"].is_object(),
            "Invalid destination project metadata"
        );
        Ok(plan)
    }
    fn store(&mut self) -> &mut V {
        Arc::make_mut(
            self.dst
                .interchange_data
                .get_or_insert_with(|| Arc::new(json!({}))),
        )
    }
}
