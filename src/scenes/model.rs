use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

const SIZE: u64 = 16;
pub(super) const PROGRAM: &str = "gpui:program";
pub(super) const SNAPSHOT: &str = "gpui:style";
pub(super) const FEED: &str = "gpui:live";

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Content {
    pub style: String,
    pub media: V,
    pub overlays: Vec<String>,
    pub hidden_overlays: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpui_style: Option<Style>,
    #[serde(flatten)]
    other: BTreeMap<String, V>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Scene {
    pub name: String,
    pub bindings: Vec<String>,
    pub content: Content,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, V>,
}
impl Scene {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.name.len() <= 512 && !self.name.chars().any(char::is_control),
            "Invalid scene name"
        );
        let ids = |list: &[String]| {
            list.len() <= 64
                && list.iter().all(|s| !s.is_empty() && s.len() <= 1024)
                && list.iter().collect::<BTreeSet<_>>().len() == list.len()
        };
        ensure!(
            ids(&self.bindings)
                && ids(&self.content.overlays)
                && ids(&self.content.hidden_overlays),
            "Invalid or duplicate scene layers or outputs (maximum 64)"
        );
        ensure!(self.content.style.len() <= 1024, "Invalid scene style");
        if let Some(style) = &self.content.gpui_style {
            style.validate()?;
        }
        Ok(())
    }
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            "Untitled scene"
        } else {
            &self.name
        }
    }
    pub fn toggle_layer(&mut self, key: &str) -> Result<()> {
        let c = &mut self.content;
        if c.overlays.iter().any(|s| s == key) {
            c.overlays.retain(|s| s != key);
            c.hidden_overlays.retain(|s| s != key);
        } else {
            ensure!(c.overlays.len() < 64, "Up to 64 scene layers");
            c.overlays.push(key.into());
        }
        Ok(())
    }
    pub fn layer(&mut self, i: usize, delta: i8) -> Result<()> {
        let c = &mut self.content;
        let key = c.overlays.get(i).context("Select an overlay")?.clone();
        if delta == 0 {
            toggle(&mut c.hidden_overlays, &key);
        } else if let Some(other) = i.checked_add_signed(delta as isize)
            && other < c.overlays.len()
        {
            c.overlays.swap(i, other);
        }
        Ok(())
    }
}
pub(super) fn toggle(list: &mut Vec<String>, key: &str) {
    if let Some(i) = list.iter().position(|s| s == key) {
        list.remove(i);
    } else {
        list.push(key.to_string());
    }
}

#[derive(Default, Clone)]
pub(super) struct Book {
    pub scenes: BTreeMap<String, Scene>,
    pub overlays: BTreeMap<String, Card>,
    pub styles: BTreeMap<String, V>,
}
fn document(path: &Path) -> Result<V> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && !info.is_symlink(),
        "Select a regular scenes JSON file"
    );
    Ok(serde_json::from_str(&crate::text::read(path, SIZE)?)?)
}
impl Book {
    pub fn load(path: &Path) -> Result<Self> {
        let mut doc = document(path)?;
        ensure!(
            doc["scenes"].is_object(),
            "Choose a scenes export or FreeShow Config/settings_synced.json"
        );
        if path.file_name().is_some_and(|s| {
            s.to_string_lossy()
                .eq_ignore_ascii_case("settings_synced.json")
        }) && doc["overlays"].is_null()
        {
            for name in ["overlays.json", "OVERLAYS.json"] {
                let p = path.with_file_name(name);
                if p.try_exists()? {
                    doc["overlays"] = document(&p)?;
                    break;
                }
            }
        }
        Self::parse(doc)
    }
    fn parse(mut doc: V) -> Result<Self> {
        let map = doc
            .get_mut("scenes")
            .and_then(V::as_object_mut)
            .context("Missing scenes")?;
        ensure!(map.len() <= 512, "Up to 512 scenes per library");
        let mut book = Self::default();
        for (id, v) in map {
            ensure!(
                !id.is_empty() && id.len() <= 1024 && v.is_object(),
                "Invalid scene"
            );
            for k in ["bindings", "content"] {
                if v[k].is_null() {
                    v.as_object_mut().unwrap().remove(k);
                }
            }
            if let Some(content) = v.get_mut("content").and_then(V::as_object_mut) {
                for k in ["style", "overlays", "hiddenOverlays"] {
                    if content.get(k).is_some_and(V::is_null) {
                        content.remove(k);
                    }
                }
            }
            let scene: Scene = serde_json::from_value(v.take())?;
            scene.validate()?;
            book.scenes.insert(id.clone(), scene);
        }
        // Never copy the rest of synced settings, credentials or unused assets.
        for scene in book.scenes.values() {
            let style = &scene.content.style;
            if !style.is_empty()
                && !book.styles.contains_key(style)
                && doc["styles"][style].is_object()
            {
                book.styles
                    .insert(style.clone(), doc["styles"][style].take());
            }
            for key in &scene.content.overlays {
                if book.overlays.contains_key(key) || !doc["overlays"][key].is_object() {
                    continue;
                }
                ensure!(book.overlays.len() < 1024, "Too many scene overlays");
                let source = doc["overlays"][key].take();
                let card = Card::read(key.clone(), json!({"overlay":source}))?;
                book.overlays.insert(key.clone(), card);
            }
        }
        Ok(book)
    }
    pub fn bytes(&self) -> Result<Vec<u8>> {
        ensure!(
            self.scenes.len() <= 512 && self.overlays.len() <= 1024,
            "Scene library is full"
        );
        for scene in self.scenes.values() {
            scene.validate()?;
        }
        let overlays = self
            .overlays
            .iter()
            .map(|(k, c)| (k, c.source()))
            .collect::<BTreeMap<_, _>>();
        #[derive(Serialize)]
        struct File<'a> {
            scenes: &'a BTreeMap<String, Scene>,
            overlays: BTreeMap<&'a String, &'a V>,
            styles: &'a BTreeMap<String, V>,
        }
        let out = serde_json::to_vec(&File {
            scenes: &self.scenes,
            overlays,
            styles: &self.styles,
        })?;
        ensure!(
            out.len() as u64 <= SIZE * 1024 * 1024,
            "Scene library exceeds {SIZE} MiB"
        );
        Ok(out)
    }
    pub fn prune(&mut self) {
        self.overlays
            .retain(|k, _| self.scenes.values().any(|s| s.content.overlays.contains(k)));
        self.styles
            .retain(|k, _| self.scenes.values().any(|s| s.content.style == *k));
    }
    pub fn merge(&mut self, mut other: Self) -> Result<usize> {
        let count = other.scenes.len();
        ensure!(count > 0, "No scenes to import");
        for (key, mut card) in other.overlays {
            if let Some(old) = self.overlays.get(&key) {
                if old.source() == card.source() {
                    continue;
                }
                card.key = id();
                for s in other.scenes.values_mut() {
                    for k in s
                        .content
                        .overlays
                        .iter_mut()
                        .chain(s.content.hidden_overlays.iter_mut())
                    {
                        if *k == key {
                            *k = card.key.clone();
                        }
                    }
                }
            }
            self.overlays.insert(card.key.clone(), card);
        }
        for (mut key, v) in other.styles {
            if self.styles.get(&key).is_some_and(|old| old != &v) {
                let new = id();
                for s in other.scenes.values_mut() {
                    if s.content.style == key {
                        s.content.style = new.clone();
                    }
                }
                key = new;
            }
            self.styles.insert(key, v);
        }
        for (mut key, mut scene) in other.scenes {
            if self.scenes.contains_key(&key) {
                key = id();
                if scene.extra.contains_key("id") {
                    scene.extra.insert("id".into(), json!(key));
                }
            }
            self.scenes.insert(key, scene);
        }
        Ok(count)
    }
}
