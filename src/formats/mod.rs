//! Native interchange readers for Renewed Vision presentations. Decoders
//! produce one intermediate representation and share all linking and limits.
use crate::show::{Show, ext, id, local_file, string};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
mod legacy;
mod lyrics;
mod rtf;
mod wire;
pub(crate) use lyrics::openlyrics;
pub(crate) fn song_rtf(data: &[u8]) -> Result<String> {
    Ok(rtf::decode(data, 1., &mut Budget::default(), true)?.plain)
}
#[cfg(test)]
mod tests;

const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_SLIDES: usize = 10_000;
const DEFAULT_RECT: [f64; 4] = [50., 88., 1820., 904.];
#[derive(Default)]
struct Budget {
    runs: usize,
    bytes: usize,
    items: usize,
    slides: usize,
    warnings: BTreeSet<&'static str>,
}
impl Budget {
    fn run(&mut self, n: usize) -> Result<()> {
        self.runs += 1;
        self.bytes += n;
        ensure!(
            self.runs <= 80_000 && self.bytes <= 8 * 1024 * 1024,
            "Too much ProPresenter text or formatting"
        );
        Ok(())
    }
    fn slide(&mut self) -> Result<()> {
        self.slides += 1;
        ensure!(self.slides <= MAX_SLIDES, "Too many ProPresenter slides");
        Ok(())
    }
    fn item(&mut self) -> Result<()> {
        self.items += 1;
        ensure!(self.items <= 20_000, "Too many slide items");
        Ok(())
    }
    fn warn(&mut self, kind: &'static str) {
        self.warnings.insert(kind);
    }
}
#[derive(Default)]
struct Slide {
    label: String,
    items: Vec<V>,
    notes: String,
    background: String,
    fill: Option<String>,
    disabled: bool,
    delay: u32,
}
#[derive(Default)]
struct Group {
    key: String,
    title: String,
    accent: Option<String>,
    slides: Vec<Slide>,
}
struct Arrangement {
    key: String,
    name: String,
    order: Vec<String>,
}
#[derive(Default)]
struct Deck {
    key: String,
    title: String,
    notes: String,
    meta: V,
    groups: Vec<Group>,
    plans: Vec<Arrangement>,
    selected: String,
    budget: Budget,
}
fn canvas(w: f64, h: f64) -> [f64; 3] {
    let (w, h) = if (16.0..=20_000.).contains(&w) && (16.0..=20_000.).contains(&h) {
        (w, h)
    } else {
        (1920., 1080.)
    };
    let scale = (1920. / w).min(1080. / h);
    [scale, (1920. - scale * w) / 2., (1080. - scale * h) / 2.]
}
fn box_style(rect: Option<[f64; 4]>, canvas: [f64; 3]) -> String {
    let [s, x, y] = canvas;
    let [left, top, w, h] = rect
        .filter(|r| {
            r.iter().all(|n| n.is_finite() && n.abs() <= 100_000.) && r[2] > 0. && r[3] > 0.
        })
        .map(|[l, t, w, h]| [x + l * s, y + t * s, w * s, h * s])
        .unwrap_or(DEFAULT_RECT);
    format!("left:{left:.3}px;top:{top:.3}px;width:{w:.3}px;height:{h:.3}px;")
}
fn text_item(body: rtf::Text, rect: Option<[f64; 4]>, canvas: [f64; 3], vertical: &str) -> V {
    json!({"type":"text","id":id(),"style":box_style(rect,canvas),
        "align":format!("align-items:{vertical};text-align:center;"),"lines":body.lines})
}
fn color(rgb: [f64; 3]) -> String {
    let scale = if rgb.iter().all(|v| *v <= 1.) {
        255.
    } else {
        1.
    };
    let [r, g, b] = rgb.map(|v| (v * scale).clamp(0., 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}
fn media_path(raw: &str, source: &Path) -> Option<PathBuf> {
    if raw.len() > 4096 || raw.is_empty() {
        return None;
    }
    let mut value = raw;
    if let Some(url) = raw.strip_prefix("file://") {
        if !url.starts_with('/') {
            return None;
        }
        value = url;
        if url.as_bytes().get(2) == Some(&b':') {
            value = &url[1..];
        }
    }
    let mut decoded = vec![];
    let bytes = value.as_bytes();
    let mut n = 0;
    while n < bytes.len() {
        if bytes[n] == b'%' {
            let hex = std::str::from_utf8(bytes.get(n + 1..n + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            n += 3;
        } else {
            decoded.push(bytes[n]);
            n += 1;
        }
    }
    let clean = String::from_utf8(decoded).ok()?.replace('\\', "/");
    if clean.contains("://")
        || clean.contains('\0')
        || clean.split('/').any(|v| v == "..")
        || !local_file(Path::new(&clean))
    {
        return None;
    }
    let path = if Path::new(&clean).is_absolute() || clean.as_bytes().get(1) == Some(&b':') {
        PathBuf::from(clean)
    } else {
        source.parent()?.join(clean)
    };
    (local_file(&path)
        && (matches!(ext(&path).as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp")
            || crate::video::video(&path)))
    .then_some(path)
}
fn title<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() || s == "Untitled" {
        fallback
    } else {
        s
    }
}
impl Deck {
    fn finish(mut self, path: &Path) -> Result<Show> {
        let fallback = path.file_stem().unwrap_or_default().to_string_lossy();
        ensure!(
            self.title.len() <= 4096 && self.plans.len() <= 512,
            "Too many arrangements or long presentation title"
        );
        let mut show = Show::new(title(&self.title, &fallback), &[]);
        if !self.key.is_empty() && self.key.len() <= 128 {
            show.key = self.key;
        }
        let base = show.layout().to_owned();
        show.data["origin"] = json!("propresenter");
        show.data["meta"] = self.meta;
        show.data["slides"] = json!({});
        show.data["layouts"][&base]["notes"] = json!(self.notes);
        show.order().clear();
        let mut by_key = HashMap::new();
        let mut total = 0;
        let mut rendered = false;
        let mut costs = Vec::new();
        for group in self.groups {
            if group.slides.is_empty() {
                continue;
            }
            ensure!(
                group.key.len() <= 256 && group.title.len() <= 512,
                "Invalid ProPresenter group"
            );
            let start = costs.len();
            let mut entry = json!({});
            let mut children = Vec::new();
            let mut parent = String::new();
            let mut count = 0usize;
            for slide in group.slides {
                ensure!(slide.label.len() <= 512, "Oversized slide label");
                if !parent.is_empty() && entry["disabled"] == true && !slide.disabled {
                    if !children.is_empty() {
                        show.data["slides"][&parent]["children"] = json!(children);
                    }
                    children.clear();
                    costs.push(count);
                    count = 0;
                    show.order().push(std::mem::take(&mut entry));
                    entry = json!({});
                    parent.clear();
                }
                count += 1;
                let key = id();
                let is_parent = parent.is_empty();
                if is_parent {
                    entry["id"] = json!(key);
                    parent = key.clone();
                } else {
                    children.push(key.clone());
                }
                let opts = if is_parent {
                    &mut entry
                } else {
                    &mut entry["children"][&key]
                };
                if slide.disabled {
                    opts["disabled"] = json!(true);
                }
                if slide.delay > 0 {
                    opts["nextTimer"] = json!(slide.delay);
                }
                if !slide.background.is_empty() {
                    if let Some(local) = media_path(&slide.background, path) {
                        let k = id();
                        let video = crate::video::video(&local);
                        if !local.is_file() {
                            self.budget.warn("missing local media");
                        }
                        show.data["media"][&k] = json!({"path":local,"name":local.file_name().unwrap_or_default().to_string_lossy(),
                            "type":if video{"video"}else{"image"},"muted":true,"loop":true});
                        opts["background"] = json!(k);
                        rendered = true;
                    } else {
                        self.budget.warn("external or unsupported media");
                    }
                }
                let mut settings = json!({});
                if let Some(fill) = slide.fill {
                    settings["color"] = json!(fill);
                    rendered = true;
                }
                if !slide.items.is_empty() {
                    rendered = true;
                }
                let mut item = json!({"group":null,"settings":settings,"notes":slide.notes,"items":slide.items});
                if is_parent {
                    item["group"] = json!(title(&group.title, title(&slide.label, "Slide")));
                    if let Some(c) = &group.accent {
                        item["color"] = json!(c);
                    }
                }
                show.data["slides"][&key] = item;
            }
            if !children.is_empty() {
                show.data["slides"][&parent]["children"] = json!(children);
            }
            costs.push(count);
            show.order().push(entry);
            if !group.key.is_empty() {
                ensure!(
                    by_key.insert(group.key, start..costs.len()).is_none(),
                    "Duplicate ProPresenter group ID"
                );
            }
        }
        ensure!(
            rendered,
            "Presentation contains no supported text, color or local media"
        );
        let default = show.order().clone();
        for plan in self.plans {
            ensure!(plan.name.len() <= 512, "Oversized arrangement name");
            let mut refs = vec![];
            for key in plan.order {
                let Some(range) = by_key.get(&key) else {
                    self.budget.warn("stale arrangement references");
                    continue;
                };
                for n in range.clone() {
                    total += costs[n];
                    ensure!(total <= 100_000, "Too many arranged slides");
                    refs.push(default[n].clone());
                }
            }
            if refs.is_empty() {
                continue;
            }
            let k = id();
            show.data["layouts"][&k] =
                json!({"name":title(&plan.name,"Arrangement"),"notes":"","slides":refs});
            if !self.selected.is_empty() && plan.key == self.selected {
                show.data["settings"]["activeLayout"] = json!(k);
            }
        }
        show.data["gpuiProPresenter"] = json!({"review":self.budget.warnings});
        show.compile()?;
        Ok(show)
    }
}
pub(crate) fn xml(path: &Path) -> Result<Show> {
    legacy::read(&crate::text::read(path, 24)?)?.finish(path)
}
// ChordPro and ProPresenter 7 share the .pro extension. Keep text files
// on the existing chord importer and never treat a damaged binary as lyrics.
pub(crate) fn pro(path: &Path) -> Result<Option<Show>> {
    let file = File::open(path)?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_FILE,
        "Choose a .pro file below 32 MiB"
    );
    let mut data = vec![];
    file.take(MAX_FILE + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= MAX_FILE, "Oversized .pro file");
    if data.starts_with(b"\xff\xfe") || data.starts_with(b"\xfe\xff") {
        return Ok(None);
    }
    if let Ok(text) = std::str::from_utf8(&data)
        && !text.bytes().any(|b| b < 32 && !b.is_ascii_whitespace())
    {
        let plain = text.trim_start_matches('\u{feff}').trim();
        if plain.starts_with('<') && plain.contains("RVPresentationDocument") {
            return Ok(Some(legacy::read(plain)?.finish(path)?));
        }
        return Ok(None);
    }
    Ok(Some(wire::read(&data, path)?.finish(path)?))
}
