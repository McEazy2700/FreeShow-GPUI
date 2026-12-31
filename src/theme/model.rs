//! The built-in table is the original FreeShow palette data, converted from
//! frontend/components/settings/tabs/defaultThemes.ts (ChurchApps, GPL-3.0).
//! Keep imported JSON as the source so newer fields survive a round trip.
use crate::{V, json, string};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::OnceLock};

pub const ROLES: [(&str, &str); 7] = [
    ("primary", "Panels"),
    ("primary-lighter", "Raised surfaces"),
    ("primary-darker", "Workspace"),
    ("primary-darkest", "Deep background"),
    ("secondary", "Accent"),
    ("text", "Text"),
    ("secondary-text", "Accent text"),
];
const MAX_CUSTOM: usize = 128;
const MAX_THEME: usize = 64 * 1024;
const MAX_STORE: usize = MAX_CUSTOM * MAX_THEME + 4096;

pub fn builtins() -> &'static [V] {
    static LIST: OnceLock<Vec<V>> = OnceLock::new();
    LIST.get_or_init(|| {
        serde_json::from_str(include_str!("builtins.json")).expect("FreeShow theme data")
    })
}

fn visible_string(s: &str) -> bool {
    s.chars().count() <= 128 && !s.chars().any(char::is_control)
}

pub fn color(raw: &str) -> Result<u32> {
    let raw = raw.trim();
    ensure!(!raw.is_empty() && raw.len() <= 80, "Invalid color");
    let mut s = raw.to_ascii_lowercase();
    if matches!(s.len(), 3 | 4 | 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        s.insert(0, '#');
    }
    if let Some(hex) = s.strip_prefix('#') {
        ensure!(
            hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid hex color"
        );
    }
    let c = crate::decoration::paint(&s).context("Use a hex or RGB color")?;
    let channels = [c.r, c.g, c.b, c.a].map(|f| (f * 255.).round() as u8);
    Ok(u32::from_be_bytes(channels))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub rgb: [u32; 7],
    pub hover: u32,
    pub focus: u32,
    pub scale: f32,
}
impl Palette {
    pub fn from_document(doc: &V) -> Result<Self> {
        ensure!(
            doc.is_object() && doc["colors"].is_object(),
            "Expected a FreeShow theme"
        );
        let name = string(&doc["name"]);
        ensure!(
            !name.trim().is_empty() && visible_string(name),
            "Enter a theme name with 1–128 characters"
        );
        ensure!(
            doc["font"].is_null() || doc["font"].is_object(),
            "Invalid theme font"
        );
        let family = &doc["font"]["family"];
        ensure!(
            family.is_null() || family.as_str().is_some_and(visible_string),
            "Invalid font family"
        );
        let size = &doc["font"]["size"];
        let scale = if size.is_null() {
            1.
        } else if let Some(s) = size.as_str() {
            if let Some(n) = s.trim().strip_suffix('%') {
                n.parse::<f32>()? / 100.
            } else {
                s.trim()
                    .trim_end_matches("em")
                    .parse::<f32>()
                    .context("Invalid theme font size")?
            }
        } else {
            size.as_f64().context("Invalid font size")? as f32
        };
        ensure!(
            (0.5..=2.).contains(&scale),
            "Font size must be between 50% and 200%"
        );
        let colors = &doc["colors"];
        let get = |k: &str, default: Option<u32>| -> Result<u32> {
            if colors[k].is_null() {
                return default.with_context(|| format!("Missing theme color • {k}"));
            }
            color(string(&colors[k])).with_context(|| format!("Invalid theme color • {k}"))
        };
        let primary = get("primary", None)?;
        let text = get("text", None)?;
        let mut rgb = [0; 7];
        for (n, (key, _)) in ROLES.iter().enumerate() {
            let fallback = match n {
                1..=3 => Some(primary),
                6 => Some(text),
                _ => None,
            };
            let rgba = get(key, fallback)?;
            ensure!(rgba & 255 != 0, "Invisible theme color • {key}");
            rgb[n] = rgba >> 8;
        }
        let neutral = if light(rgb[0]) {
            0x00000000
        } else {
            0xffffff00
        };
        Ok(Self {
            rgb,
            hover: get("hover", Some(neutral | 0x12))?,
            focus: get("focus", Some(neutral | 0x24))?,
            scale,
        })
    }
}
pub fn light(rgb: u32) -> bool {
    let [_, r, g, b] = rgb.to_be_bytes();
    (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) > 140000
}

pub fn document(raw: V) -> Result<V> {
    let doc = if raw["theme"].is_object() && raw["colors"].is_null() {
        raw["theme"].clone()
    } else {
        raw
    };
    validate_document(&doc)?;
    Ok(doc)
}
fn validate_document(doc: &V) -> Result<()> {
    Palette::from_document(doc)?;
    ensure!(
        serde_json::to_vec(doc)?.len() <= MAX_THEME,
        "Theme exceeds 64 KiB"
    );
    Ok(())
}
pub fn read(path: &Path) -> Result<Vec<V>> {
    ensure!(crate::local_file(path), "Choose a local theme file");
    let text = crate::text::read(path, 1)?;
    let data: V =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).context("Invalid theme JSON")?;
    if data["colors"].is_object() || data["theme"].is_object() {
        return Ok(vec![document(data)?]);
    }
    // A portable FreeShow themes.json store is keyed by theme ID.
    let batch = if let Some(m) = data.as_object() {
        m.values().cloned().collect::<Vec<_>>()
    } else {
        data.as_array().context("Expected theme data")?.clone()
    };
    ensure!(
        (1..=MAX_CUSTOM).contains(&batch.len()),
        "Choose a theme or a library of up to 128 themes"
    );
    batch.into_iter().map(document).collect()
}
pub fn export(path: &Path, doc: &V) -> Result<()> {
    ensure!(crate::local_file(path), "Choose a local destination");
    validate_document(doc)?;
    crate::show::save(path, &serde_json::to_vec_pretty(doc)?)
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Book {
    pub active: usize,
    custom: Vec<V>,
}
impl Book {
    pub fn all(&self) -> impl Iterator<Item = &V> {
        builtins().iter().chain(self.custom.iter())
    }
    pub fn get(&self, n: usize) -> Result<&V> {
        self.all().nth(n).context("Select a theme")
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(self.custom.len() <= MAX_CUSTOM, "Up to 128 custom themes");
        self.get(self.active)?;
        for doc in &self.custom {
            validate_document(doc)?;
        }
        Ok(())
    }
    pub fn load(path: &Path) -> Result<Self> {
        use std::io::Read;
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = vec![];
        file.take(MAX_STORE as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_STORE, "Theme library too large");
        let s: Self = serde_json::from_slice(&bytes)?;
        s.validate()?;
        Ok(s)
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        crate::show::save(path, &serde_json::to_vec(self)?)
    }
    pub fn append(&mut self, doc: V) -> Result<usize> {
        ensure!(self.custom.len() < MAX_CUSTOM, "Up to 128 custom themes");
        let i = builtins().len() + self.custom.len();
        self.custom.push(document(doc)?);
        Ok(i)
    }
    pub fn update(&mut self, mut doc: V, copy: bool) -> Result<()> {
        ensure!(doc.is_object(), "Expected a theme");
        doc["default"] = json!(false);
        if copy || self.active < builtins().len() {
            self.active = self.append(doc)?;
        } else {
            *self
                .custom
                .get_mut(self.active - builtins().len())
                .context("Missing theme")? = document(doc)?;
        }
        Ok(())
    }
    pub fn remove(&mut self) -> Result<()> {
        let i = self
            .active
            .checked_sub(builtins().len())
            .context("Built-in themes cannot be deleted")?;
        ensure!(i < self.custom.len(), "Missing theme");
        self.custom.remove(i);
        self.active = 0;
        Ok(())
    }
}
