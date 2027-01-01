//! Project overlay library and ordered live overlay snapshots. Only the raw
//! document is persisted. Output windows share immutable compiled cue layers.
use crate::{
    Cue, Project, Show,
    project::archive,
    show::{id, string},
};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    fs::{self, File},
    io::{Read, Seek},
    path::Path,
    sync::Arc,
    time::Duration,
};
mod live;
mod tray;
pub(crate) use live::Stack;
pub(crate) use tray::{Action, Editor, page_for};
#[cfg(test)]
mod tests;

const MAX_ITEMS: usize = 256;
const MAX_DOC: u64 = 8 * 1024 * 1024;
const MAX_DURATION: f64 = 86400.;

#[derive(Clone, Serialize)]
pub(crate) struct Card {
    pub(crate) key: String,
    document: Arc<V>,
    #[serde(skip)]
    cue: Arc<Cue>,
    #[serde(skip)]
    unsupported: usize,
}
impl<'de> Deserialize<'de> for Card {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let mut v = V::deserialize(de)?;
        if let Some(message) = v.as_str() {
            return Self::message(message).map_err(serde::de::Error::custom);
        }
        if !v.is_object() {
            return Err(serde::de::Error::custom("Invalid overlay entry"));
        }
        let key = string(&v["key"]).to_owned();
        Self::read(key, v["document"].take()).map_err(serde::de::Error::custom)
    }
}
impl From<&str> for Card {
    fn from(message: &str) -> Self {
        Self::message(message).expect("valid built-in overlay")
    }
}
fn text_item(message: &str) -> V {
    let lines = message
        .split('\n')
        .map(|s| json!({"align":"","text":[{"value":s,"style":"font-size:68px;color:#ffffff;"}]}))
        .collect::<Vec<_>>();
    json!({"id":id(),"type":"text","align":"align-items:center;text-align:center;",
        "style":"top:870px;left:80px;width:1760px;height:150px;background-color:rgba(0,0,0,0.80);padding:12px;","lines":lines})
}
impl Card {
    pub(crate) fn history_document(&self) -> &Arc<V> {
        &self.document
    }
    pub(crate) fn api_id(&self) -> &str {
        &self.key
    }
    pub(crate) fn api_locked(&self) -> bool {
        self.locked()
    }
    pub(crate) fn message(message: &str) -> Result<Self> {
        ensure!(message.len() <= 65536, "Message exceeds 64 KiB");
        let name = message
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect::<String>();
        Self::read(
            id(),
            json!({"overlay":{"name":name,"category":null,"color":null,"items":[text_item(message)]}}),
        )
    }
    fn capture(show: &Show, cue: &Cue) -> Result<Self> {
        let items = &show.data["slides"][&cue.id]["items"];
        ensure!(
            items.as_array().is_some_and(|v| !v.is_empty()),
            "This slide has no items"
        );
        Self::read(
            id(),
            json!({"overlay":{"name":format!("{} · {}",show.name(),cue.group),"category":null,"color":null,"items":items}}),
        )
    }
    pub(crate) fn read(key: String, mut doc: V) -> Result<Self> {
        ensure!(!key.is_empty() && key.len() <= 1024, "Invalid overlay ID");
        if doc["items"].is_array() && !doc["overlay"].is_object() {
            doc = json!({"overlay":doc});
        }
        let v = &doc["overlay"];
        ensure!(v.is_object(), "Missing FreeShow overlay");
        let items = v["items"].as_array().context("Missing overlay items")?;
        ensure!(
            items.len() <= MAX_ITEMS && items.iter().all(V::is_object),
            "Expected up to {MAX_ITEMS} overlay items"
        );
        if !v["displayDuration"].is_null() {
            ensure!(
                v["displayDuration"]
                    .as_f64()
                    .is_some_and(|n| (0.0..=MAX_DURATION).contains(&n)),
                "Overlay duration must be between 0 and 86400 seconds"
            );
        }
        ensure!(
            serde_json::to_vec(&doc)?.len() <= MAX_DOC as usize,
            "Overlay data exceeds 8 MiB"
        );
        let mut show = Show::new("Overlay", &[]);
        show.data["slides"][&show.cues[0].id]["items"] = v["items"].clone();
        show.compile()?;
        let cue = show.cues[0].clone();
        let unsupported = items
            .iter()
            .enumerate()
            .filter(|(i, item)| {
                !cue.layers.iter().any(|l| l.item == *i)
                    || matches!(
                        string(&item["type"]),
                        "website" | "video" | "audio" | "web" | "camera" | "timer" | "visualizer"
                    )
            })
            .count()
            + usize::from(v["actions"].as_array().is_some_and(|a| !a.is_empty()));
        Ok(Self {
            key,
            document: Arc::new(doc),
            cue,
            unsupported,
        })
    }
    pub(crate) fn source(&self) -> &V {
        &self.document["overlay"]
    }
    pub(crate) fn name(&self) -> &str {
        self.source()["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or("Overlay")
    }
    fn locked(&self) -> bool {
        self.source()["locked"] == true
    }
    fn under(&self) -> bool {
        self.source()["placeUnderSlide"] == true
    }
    fn duration(&self) -> Option<Duration> {
        self.source()["displayDuration"]
            .as_f64()
            .filter(|n| *n > 0.)
            .map(Duration::from_secs_f64)
    }
    pub(crate) fn notice(&self) -> String {
        if self.unsupported == 0 {
            format!("Imported overlay • {}", self.name())
        } else {
            format!(
                "{} • {} unsupported items or actions retained, review before presenting",
                self.name(),
                self.unsupported
            )
        }
    }
    pub(crate) fn import(path: &Path, folder: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let mut magic = [0; 2];
        file.read_exact(&mut magic)?;
        file.rewind()?;
        if magic == *b"PK" {
            fs::create_dir_all(folder)?;
            let stage = tempfile::Builder::new()
                .prefix("overlay-")
                .tempdir_in(folder)?;
            let doc = futures::executor::block_on(archive::unpack(file, stage.path()))?;
            let card = Self::read(id(), doc)?;
            let _ = stage.keep();
            Ok(card)
        } else {
            let mut bytes = Vec::new();
            file.take(MAX_DOC + 1).read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= MAX_DOC as usize,
                "Overlay file exceeds 8 MiB"
            );
            Self::read(
                id(),
                serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?,
            )
        }
    }
    fn export(&self, path: &Path, packed: bool) -> Result<()> {
        let mut doc = (*self.document).clone();
        if packed {
            futures::executor::block_on(archive::pack(doc, path))?;
        } else {
            doc.as_object_mut().unwrap().remove("files");
            crate::show::save(path, &serde_json::to_vec(&doc)?)?;
        }
        Ok(())
    }
}

impl Project {
    // Keep unknown or invalid metadata in the original manifest. Valid overlays
    // live in one place so deletion, editing, undo and exports agree.
    pub(crate) fn read_overlays(&mut self, data: &mut V) -> Result<()> {
        if let Some(map) = data.get_mut("overlays").and_then(V::as_object_mut) {
            ensure!(map.len() <= 4096, "Too many overlays in this project");
            map.retain(|key, source| {
                if let Ok(card) = Card::read(key.clone(), json!({"overlay":source})) {
                    self.overlays.push(card);
                    false
                } else {
                    true
                }
            });
        }
        Ok(())
    }
    pub(crate) fn write_overlays(&self, data: &mut V) -> Result<()> {
        if self.overlays.is_empty() {
            return Ok(());
        }
        if data["overlays"].is_null() {
            data["overlays"] = json!({});
        }
        let map = data["overlays"]
            .as_object_mut()
            .context("Invalid overlay table")?;
        for c in &self.overlays {
            ensure!(!map.contains_key(&c.key), "Duplicate overlay ID");
            map.insert(c.key.clone(), c.source().clone());
        }
        Ok(())
    }
    fn referenced(&self, key: &str) -> bool {
        fn walk(v: &V, key: &str) -> bool {
            match v {
                V::Array(a) => a.iter().any(|n| walk(n, key)),
                V::Object(map) => {
                    map.get("overlayId").is_some_and(|v| v == key)
                        || (v["type"] == "overlay" && v["id"] == key)
                        || map
                            .get("overlays")
                            .and_then(V::as_array)
                            .is_some_and(|a| a.iter().any(|v| v == key))
                        || map.values().any(|v| walk(v, key))
                }
                _ => false,
            }
        }
        self.interchange_data
            .as_deref()
            .is_some_and(|d| walk(d, key))
            || self.shows.iter().any(|s| walk(&s.data, key))
    }
}
