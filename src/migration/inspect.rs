use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::catalog) struct Folder {
    pub name: String,
    pub parent: usize,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(in crate::catalog) enum Kind {
    Stage,
    Template,
    Overlay,
    Theme,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Stage => "Stage",
            Self::Template => "Template",
            Self::Overlay => "Overlay",
            Self::Theme => "Theme",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(in crate::catalog) struct Asset {
    #[serde(default)]
    pub key: Option<String>,
    pub kind: Kind,
    pub title: String,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(in crate::catalog) struct Report {
    pub folders: Vec<Folder>,
    pub parents: HashMap<String, usize>,
    pub notes: Vec<String>,
    pub unavailable: usize,
    pub unverified: usize,
    pub private: usize,
    pub archived: usize,
    pub ignored: usize,
    pub assets: Vec<Asset>,
    pub preserved: Vec<String>,
    #[serde(default)]
    pub general: super::general::General,
    pub mode: Option<crate::views::Mode>,
    pub columns: Option<usize>,
    pub language: Option<String>,
    pub panes: V,
}
fn clipped(v: &V) -> String {
    string(v)
        .chars()
        .take(128)
        .filter(|c| !c.is_control())
        .collect()
}
impl Report {
    pub fn folder_of(&self, key: &str) -> usize {
        self.parents.get(key).copied().unwrap_or_default()
    }
    pub fn path(&self, index: usize) -> String {
        let mut cursor = index;
        let mut names = vec![];
        while let Some(folder) = self.folders.get(cursor) {
            names.push(folder.name.as_str());
            if cursor == 0 || names.len() >= 66 {
                break;
            }
            cursor = folder.parent;
        }
        names.reverse();
        names.join("  /  ")
    }
    fn note(&mut self, text: String) {
        if self.notes.len() < 48 {
            self.notes.push(text);
        }
    }
    fn tree(&mut self, b: &Book, refs: &V) -> Result<()> {
        let mut keys = HashMap::new();
        self.folders.push(Folder {
            name: "Home".into(),
            parent: 0,
        });
        for (key, data) in refs["folders"].as_object().into_iter().flatten() {
            if data["deleted"] == true || !data.is_object() || key.is_empty() || key == "/" {
                self.ignored += 1;
                continue;
            }
            ensure!(
                self.folders.len() <= 50_000 && key.len() <= 1024,
                "Missing or excessive folder data"
            );
            let name = clipped(&data["name"]);
            keys.insert(key.as_str(), self.folders.len());
            self.folders.push(Folder {
                name: if name.trim().is_empty() {
                    "Untitled folder".into()
                } else {
                    name
                },
                parent: 0,
            });
        }
        for (key, &i) in &keys {
            let parent = string(&refs["folders"][*key]["parent"]);
            self.folders[i].parent = keys.get(parent).copied().unwrap_or(0);
            if self.folders[i].parent == 0 && !matches!(parent, "" | "/") {
                self.note(format!(
                    "Missing parent for folder {} • moved to Home",
                    self.folders[i].name
                ));
            }
        }
        for i in 1..self.folders.len() {
            let mut cursor = i;
            let mut depth = 0;
            while cursor != 0 {
                cursor = self.folders[cursor].parent;
                depth += 1;
                if cursor == i || depth > 64 {
                    self.note(format!(
                        "Cycle or excessive nesting at {} • moved to Home",
                        self.folders[i].name
                    ));
                    self.folders[i].parent = 0;
                    break;
                }
            }
        }
        let entries = b
            .entries
            .iter()
            .map(|e| (e.key.as_str(), e))
            .collect::<HashMap<_, _>>();
        self.private = b.entries.iter().filter(|e| e.private).count();
        self.archived = b.plans.iter().filter(|p| p.archived).count();
        self.ignored += refs["projects"]
            .as_object()
            .map_or(0, |m| m.len().saturating_sub(b.plans.len()));
        for p in &b.plans {
            let v = &refs["projects"][&p.key];
            let parent = string(&v["parent"]);
            if let Some(&i) = keys.get(parent) {
                self.parents.insert(p.key.clone(), i);
            } else if !matches!(parent, "" | "/") {
                self.note(format!("{} • missing folder, filed in Home", p.title));
            }
            let mut missing = 0;
            let mut hidden = 0;
            for r in v["shows"].as_array().into_iter().flatten() {
                let key = string(&r["id"]);
                match string(&r["type"]) {
                    "show" | "" => {
                        if !entries.contains_key(key) {
                            missing += 1;
                        }
                    }
                    "overlay" => {
                        if refs["overlays"].get(key).is_none() {
                            missing += 1;
                        }
                    }
                    "section" | "DIVIDER" | "audio" | "video" | "image" => {}
                    _ => hidden += 1,
                }
            }
            if missing > 0 || p.count == 0 {
                self.unavailable += 1;
                self.note(if p.count == 0 {
                    format!("{} • empty service retained", p.title)
                } else {
                    format!("{} • {missing} missing show or overlay references", p.title)
                });
            }
            if hidden > 0 {
                self.note(format!(
                    "{} • {hidden} project items may only round-trip on export",
                    p.title
                ));
            }
        }
        Ok(())
    }
    fn settings(&mut self, v: &V) {
        self.general = super::general::General::read(v);
        self.columns = v["slidesOptions"]["columns"]
            .as_u64()
            .filter(|n| (1..=8).contains(n))
            .map(|n| n as usize);
        self.mode = serde_json::from_value(v["slidesOptions"]["mode"].clone()).ok();
        if let Some(code) = v["language"].as_str() {
            self.language = crate::locale::choices()
                .iter()
                .find(|(k, _)| k == code)
                .map(|(k, _)| k.clone());
        }
        for (k, value, min, max) in [
            ("left", &v["resized"]["leftPanel"], 180, 480),
            ("right", &v["resized"]["rightPanel"], 200, 480),
            ("tray", &v["drawer"]["height"], 155, 800),
        ] {
            if let Some(size) = value.as_u64().filter(|n| (min..=max).contains(n)) {
                self.panes[k] = json!(size);
            }
        }
    }
    fn assets(&mut self, dir: &Path, kind: Kind, docs: &V, budget: &mut usize) -> Result<()> {
        for (key, doc) in docs.as_object().into_iter().flatten() {
            if !doc.is_object() || doc["deleted"] == true {
                self.ignored += 1;
                continue;
            }
            ensure!(self.assets.len() < 12_000, "Too many imported settings");
            let title = clipped(&doc["name"]);
            let data = serde_json::to_vec(doc)?;
            *budget = budget
                .checked_sub(data.len())
                .context("Combined asset metadata exceeds 128 MiB")?;
            let path = dir.join(format!("item-{}.json", self.assets.len()));
            fs::write(path, data)?;
            self.assets.push(Asset {
                key: Some(key.clone()),
                kind,
                title: if title.is_empty() {
                    kind.title().to_owned()
                } else {
                    title
                },
            });
        }
        Ok(())
    }
    pub fn inspect(book: &Book, cfg: &Path, source: &Path) -> Result<Self> {
        let mut report = Self::default();
        let refs = book.references()?;
        report.tree(book, &refs)?;
        let prefs = store::configuration(cfg, "settings")?;
        report.settings(&prefs);
        let mut synced = store::configuration(cfg, "settings_synced")?;
        let mut preserved = json!({});
        for key in [
            "groups",
            "styles",
            "timers",
            "overlayCategories",
            "templateCategories",
            "customMetadata",
            "scriptureSettings",
        ] {
            if synced[key].is_object() {
                preserved[key] = synced[key].take();
            }
        }
        let events = store::configuration(cfg, "events")?;
        let projects = store::configuration(cfg, "projects")?;
        if projects["projectTemplates"].is_object() {
            preserved["projectTemplates"] = projects["projectTemplates"].clone();
        }
        if !events.as_object().is_none_or(|m| m.is_empty()) {
            preserved["events"] = events;
        }
        for (key, v) in preserved.as_object().into_iter().flatten() {
            let count = v.as_object().map_or(0, |v| v.len());
            if count > 0 {
                report.preserved.push(format!("{key} ({count})"));
            }
        }
        let mut paths = HashSet::new();
        for (i, _) in book.entries.iter().enumerate() {
            let s = book.load(i)?;
            for v in s.data["media"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(_, v)| v)
            {
                let path = v["path"]
                    .as_str()
                    .or_else(|| v["id"].as_str())
                    .unwrap_or("");
                if path.is_empty()
                    || path.len() > 4096
                    || paths.len() >= 100_000
                    || !paths.insert(path.to_owned())
                {
                    continue;
                }
                // Never probe arbitrary targets from an untrusted archive.
                if store::relocated(source, path).is_none() {
                    report.unverified += 1;
                }
            }
        }
        let mut budget = 128 * 1024 * 1024;
        report.assets(&book.dir, Kind::Overlay, &refs["overlays"], &mut budget)?;
        report.assets(&book.dir, Kind::Template, &refs["templates"], &mut budget)?;
        for (kind, name) in [(Kind::Stage, "stage"), (Kind::Theme, "themes")] {
            report.assets(
                &book.dir,
                kind,
                &store::configuration(cfg, name)?,
                &mut budget,
            )?;
        }
        fs::write(
            book.dir.join("portable.json"),
            serde_json::to_vec(&preserved)?,
        )?;
        Ok(report)
    }
}
