//! Static PowerPoint conversion into ordinary editable FreeShow items.
//! No Office runtime, linked resource retrieval, macros or embedded programs.
use crate::show::{Show, id};
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};
mod art;
mod charts;
pub(crate) mod export;
mod format;
mod package;
use format::{DefaultBox, Palette, fill, ph_kind, placeholder};
use package::{Links, Package, Part};

type Node<'a> = roxmltree::Node<'a, 'a>;
fn child<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.children().find(|n| n.has_tag_name(name))
}
fn desc<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.descendants().find(|n| n.has_tag_name(name))
}
fn num(node: Node<'_>, key: &str, default: f64) -> f64 {
    node.attribute(key)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && v.abs() <= 1.0e10)
        .unwrap_or(default)
}
fn on(v: &str) -> bool {
    matches!(v, "1" | "true" | "on")
}
fn rel<'a>(node: Node<'a>, key: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == key && a.namespace().is_some())
        .map(|a| a.value())
}

#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
impl Rect {
    fn css(self) -> String {
        format!(
            "left:{:.3}px;top:{:.3}px;width:{:.3}px;height:{:.3}px;",
            self.x, self.y, self.w, self.h
        )
    }
    fn pixels(self, max: f64) -> (u32, u32) {
        let scale = (max / self.w.max(self.h)).min(1.);
        (
            (self.w * scale).round().clamp(1., max) as u32,
            (self.h * scale).round().clamp(1., max) as u32,
        )
    }
}
#[derive(Clone, Copy)]
struct Transform {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
}
impl Transform {
    fn bounds(self, xf: Node<'_>) -> Option<Rect> {
        let off = child(xf, "off")?;
        let ext = child(xf, "ext")?;
        let r = Rect {
            x: self.x + self.sx * num(off, "x", 0.),
            y: self.y + self.sy * num(off, "y", 0.),
            w: self.sx * num(ext, "cx", 0.),
            h: self.sy * num(ext, "cy", 0.),
        };
        (r.w > 0. && r.h > 0. && r.w < 1e7 && r.h < 1e7 && r.x.abs() < 1e7 && r.y.abs() < 1e7)
            .then_some(r)
    }
    fn group(self, xf: Node<'_>) -> Self {
        let Some(r) = self.bounds(xf) else {
            return self;
        };
        let (Some(off), Some(ext)) = (child(xf, "chOff"), child(xf, "chExt")) else {
            return self;
        };
        let (w, h) = (num(ext, "cx", 0.), num(ext, "cy", 0.));
        if w <= 0. || h <= 0. {
            return self;
        }
        let (sx, sy) = (r.w / w, r.h / h);
        Self {
            x: r.x - num(off, "x", 0.) * sx,
            y: r.y - num(off, "y", 0.) * sy,
            sx,
            sy,
        }
    }
}

struct Work {
    left: usize,
    warnings: BTreeSet<&'static str>,
}
impl Work {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.left = self
            .left
            .checked_sub(n)
            .context("PowerPoint drawing complexity limit exceeded")?;
        Ok(())
    }
    fn warn(&mut self, message: &'static str) {
        self.warnings.insert(message);
    }
}
struct Deck<'a> {
    package: &'a Package,
    art: art::Art<'a>,
    canvas: Rect,
    scale: f64,
    work: Work,
}
struct Page {
    defs: HashMap<String, DefaultBox>,
    colors: Palette,
    items: Vec<V>,
}
impl Page {
    fn image(&mut self, path: PathBuf, rect: Rect) {
        self.items
            .push(json!({"type":"media","src":path,"style":rect.css()}));
    }
}

impl Deck<'_> {
    fn picture(
        &mut self,
        page: &mut Page,
        links: &Links,
        fill: Node<'_>,
        rect: Rect,
        xf: Option<Node<'_>>,
    ) -> Result<()> {
        let target = child(fill, "blip")
            .and_then(|n| rel(n, "embed"))
            .and_then(|id| links.get(id, "image"));
        let crop = child(fill, "srcRect")
            .map(|n| ["l", "t", "r", "b"].map(|key| num(n, key, 0.)))
            .unwrap_or_default();
        let flip = ["flipH", "flipV"].map(|key| xf.and_then(|n| n.attribute(key)).is_some_and(on));
        if let Some(path) = target
            && let Some(p) = self.art.picture(self.package, path, rect, crop, flip)?
        {
            page.image(p, rect);
        } else {
            self.work.warn("linked or unsupported pictures");
        }
        Ok(())
    }
    fn shapes(
        &mut self,
        page: &mut Page,
        links: &Links,
        tree: Node<'_>,
        tr: Transform,
        ancestor: bool,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth <= 16, "PowerPoint shape groups nested too deeply");
        for shape in tree.children().filter(|n| n.is_element()) {
            self.work.spend(1)?;
            let tag = shape.tag_name().name();
            match tag {
                "grpSp" => {
                    let next = child(shape, "grpSpPr")
                        .and_then(|n| child(n, "xfrm"))
                        .map_or(tr, |xf| tr.group(xf));
                    self.shapes(page, links, shape, next, ancestor, depth + 1)?;
                    continue;
                }
                "AlternateContent" => {
                    if let Some(fallback) =
                        child(shape, "Fallback").or_else(|| child(shape, "Choice"))
                    {
                        self.shapes(page, links, fallback, tr, ancestor, depth + 1)?;
                    }
                    self.work.warn("alternate Office graphics");
                    continue;
                }
                "graphicFrame" => {
                    if child(shape, "nvGraphicFramePr")
                        .and_then(|n| child(n, "cNvPr"))
                        .and_then(|n| n.attribute("hidden"))
                        .is_some_and(on)
                    {
                        continue;
                    }
                    let rect = child(shape, "xfrm")
                        .and_then(|xf| tr.bounds(xf))
                        .unwrap_or(self.canvas);
                    if let Some(table) = desc(shape, "tbl") {
                        let (item, count, merged) =
                            crate::table::powerpoint(table, rect.css(), self.scale, |n| {
                                fill(n, &page.colors)
                            })?;
                        self.work.spend(count)?;
                        if merged {
                            self.work.warn("merged table cells");
                        }
                        page.items.push(item);
                    } else if let Some(chart) = desc(shape, "chart") {
                        let path = rel(chart, "id")
                            .and_then(|key| links.get(key, "chart"))
                            .filter(|path| {
                                path.starts_with("ppt/")
                                    && path.ends_with(".xml")
                                    && self.package.parts.contains_key(*path)
                            });
                        if let Some(path) = path {
                            let items = charts::read(
                                self.package,
                                path,
                                rect,
                                &page.colors,
                                &mut self.work,
                            )?;
                            page.items.extend(items);
                        } else {
                            self.work.warn("missing or linked charts");
                        }
                    } else {
                        self.work.warn("unsupported graphics or SmartArt");
                    }
                    continue;
                }
                "cxnSp" => {
                    self.work.warn("connectors");
                    continue;
                }
                "pic" | "sp" => {}
                _ => continue,
            }
            if desc(shape, "cNvPr")
                .and_then(|n| n.attribute("hidden"))
                .is_some_and(on)
            {
                continue;
            }
            let props = child(shape, "spPr");
            let xf = props.and_then(|n| child(n, "xfrm"));
            if xf.is_some_and(|x| num(x, "rot", 0.) != 0.) {
                self.work.warn("rotation");
            }
            let direct = xf.and_then(|x| tr.bounds(x));
            if ancestor && placeholder(shape).is_some() {
                format::register_defaults(shape, direct, &mut page.defs, &page.colors);
                continue;
            }
            let base = format::inherited(shape, &page.defs);
            let title = matches!(ph_kind(shape), "ctrTitle" | "title");
            let rect = direct.or(base.rect).unwrap_or_else(|| {
                self.work.warn("automatic placeholder positions");
                let c = self.canvas;
                Rect {
                    x: c.x + 0.05 * c.w,
                    y: c.y + if title { 0.04 * c.h } else { 0.25 * c.h },
                    w: c.w * 0.9,
                    h: if title { 0.17 * c.h } else { 0.68 * c.h },
                }
            });
            if let Some(p) = props {
                if let Some(ink) = child(p, "solidFill").and_then(|n| fill(n, &page.colors)) {
                    let kind = child(p, "prstGeom")
                        .and_then(|n| n.attribute("prst"))
                        .unwrap_or("rect");
                    if let Some(shape) = crate::shapes::powerpoint(kind, ink, &rect.css()) {
                        page.items.push(shape);
                    } else {
                        if !matches!(
                            kind,
                            "rect" | "ellipse" | "roundRect" | "triangle" | "diamond"
                        ) {
                            self.work.warn("complex shapes");
                        }
                        page.image(self.art.shape(kind, ink, rect)?, rect);
                    }
                }
                if child(p, "gradFill").is_some() || child(p, "custGeom").is_some() {
                    self.work.warn("gradients or custom geometry");
                }
            }
            if let Some(picture) =
                child(shape, "blipFill").or_else(|| props.and_then(|p| child(p, "blipFill")))
            {
                self.picture(page, links, picture, rect, xf)?;
            }
            if let Some(body) = child(shape, "txBody")
                && let Some(item) = format::text_box(
                    body,
                    rect,
                    base,
                    title,
                    self.scale,
                    &page.colors,
                    &mut self.work,
                )?
            {
                page.items.push(item);
            }
        }
        Ok(())
    }
    fn slide(&mut self, path: &str, index: usize, show: &mut Show) -> Result<()> {
        let slide = self.package.part(path)?;
        let root = slide.doc.root_element();
        ensure!(root.has_tag_name("sld"), "Expected PowerPoint slide");
        let layout = slide
            .links
            .path("slideLayout")
            .map(|p| self.package.part(p))
            .transpose()?;
        let master = layout
            .as_ref()
            .and_then(|l| l.links.path("slideMaster"))
            .map(|p| self.package.part(p))
            .transpose()?;
        let colors = format::theme(self.package, master.as_ref())?;
        let mut page = Page {
            defs: HashMap::new(),
            colors,
            items: vec![],
        };
        if let Some(m) = &master
            && let Some(styles) = desc(m.doc.root_element(), "txStyles")
        {
            for (kind, key) in [
                ("titleStyle", "title"),
                ("bodyStyle", "body"),
                ("otherStyle", "other"),
            ] {
                let mut base = DefaultBox::default();
                let style = child(styles, kind)
                    .and_then(|s| child(s, "lvl1pPr"))
                    .and_then(|s| child(s, "defRPr"));
                base.font.update(style, &page.colors);
                page.defs.insert(key.into(), base);
            }
        }
        for n in root.descendants().filter(|n| n.is_element()) {
            match n.tag_name().name() {
                "timing" | "transition" => self.work.warn("animations and transitions"),
                "audioFile" | "videoFile" | "media" => self.work.warn("audio or video"),
                "hlinkClick" | "hlinkHover" => self.work.warn("interactive links"),
                _ => {}
            }
        }
        let sources = [master.as_ref(), layout.as_ref(), Some(&slide)];
        let mut bg = 0xffffff;
        for part in sources.into_iter().rev().flatten() {
            let Some(background) =
                child(part.doc.root_element(), "cSld").and_then(|s| child(s, "bg"))
            else {
                continue;
            };
            if let Some(solid) = desc(background, "solidFill")
                .or_else(|| child(background, "bgRef"))
                .and_then(|n| fill(n, &page.colors))
            {
                bg = solid >> 8;
            } else if let Some(picture) = desc(background, "blipFill") {
                self.picture(&mut page, &part.links, picture, self.canvas, None)?;
            } else {
                self.work.warn("complex backgrounds");
            }
            break;
        }
        if self.canvas.x > 0.1 || self.canvas.y > 0.1 {
            let canvas = self.art.shape("rect", (bg << 8) | 255, self.canvas)?;
            page.items.insert(
                0,
                json!({"type":"media","src":canvas,"style":self.canvas.css()}),
            );
            bg = 0;
        }
        let tr = Transform {
            x: self.canvas.x,
            y: self.canvas.y,
            sx: self.scale,
            sy: self.scale,
        };
        for (i, part) in sources.into_iter().enumerate() {
            let Some(p) = part else {
                continue;
            };
            let Some(tree) = child(p.doc.root_element(), "cSld").and_then(|n| child(n, "spTree"))
            else {
                continue;
            };
            let before = page.items.len();
            self.shapes(&mut page, &p.links, tree, tr, i != 2, 0)?;
            if i == 0 && root.attribute("showMasterSp").is_some_and(|v| !on(v)) {
                page.items.truncate(before);
            }
        }
        let notes = slide
            .links
            .path("notesSlide")
            .map(|p| notes(self.package, p))
            .transpose()?
            .unwrap_or_default();
        let title = child(root, "cSld")
            .and_then(|n| n.attribute("name"))
            .filter(|s| !s.trim().is_empty() && s.len() <= 180)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Slide {}", index + 1));
        let key = id();
        show.data["slides"][&key] = json!({"group":title,"notes":notes,"items":page.items,"settings":{"color":format!("#{bg:06x}")}});
        let mut entry = json!({"id":key,"transition":{"type":"none","duration":0}});
        if root.attribute("show").is_some_and(|s| !on(s)) {
            entry["disabled"] = json!(true);
        }
        show.order().push(entry);
        Ok(())
    }
}

fn notes(package: &Package, path: &str) -> Result<String> {
    let xml = package.xml(path)?;
    let mut paragraphs = vec![];
    for shape in xml.descendants().filter(|n| n.has_tag_name("sp")) {
        if placeholder(shape).is_some() && ph_kind(shape) != "body" {
            continue;
        }
        let Some(body) = child(shape, "txBody") else {
            continue;
        };
        for p in body.children().filter(|n| n.has_tag_name("p")) {
            let line = p
                .descendants()
                .filter_map(|v| {
                    if v.has_tag_name("br") {
                        Some("\n")
                    } else if v.has_tag_name("t") {
                        v.text()
                    } else {
                        None
                    }
                })
                .collect::<String>();
            paragraphs.push(line);
        }
    }
    Ok(paragraphs.join("\n").trim().to_string())
}

pub(super) fn read(path: &Path) -> Result<Show> {
    convert(path, &crate::home().join("imports"))
}
fn convert(path: &Path, imports: &Path) -> Result<Show> {
    let package = futures::executor::block_on(Package::open(path))?;
    let presentation = package.part("ppt/presentation.xml")?;
    let root = presentation.doc.root_element();
    ensure!(
        root.has_tag_name("presentation"),
        "Missing PowerPoint presentation"
    );
    let order = child(root, "sldIdLst").context("No PowerPoint slide order")?;
    let size = child(root, "sldSz");
    let (w, h) = size
        .map(|s| (num(s, "cx", 0.), num(s, "cy", 0.)))
        .unwrap_or((12192000., 6858000.));
    ensure!(
        (10000.0..=1e9).contains(&w) && (10000.0..=1e9).contains(&h),
        "Invalid PowerPoint slide size"
    );
    let scale = (1920. / w).min(1080. / h);
    let canvas = Rect {
        x: (1920. - w * scale) * 0.5,
        y: (1080. - h * scale) * 0.5,
        w: w * scale,
        h: h * scale,
    };
    std::fs::create_dir_all(imports)?;
    let stage = tempfile::Builder::new()
        .prefix("powerpoint-")
        .tempdir_in(imports)?;
    let mut deck = Deck {
        package: &package,
        art: art::Art::new(stage.path()),
        canvas,
        scale,
        work: Work {
            left: 100_000,
            warnings: BTreeSet::new(),
        },
    };
    let mut s = Show::new(&path.file_stem().unwrap_or_default().to_string_lossy(), &[]);
    s.order().clear();
    s.data["slides"] = json!({});
    for (i, n) in order
        .children()
        .filter(|n| n.has_tag_name("sldId"))
        .enumerate()
    {
        ensure!(i < 1000, "PowerPoint decks are limited to 1,000 slides");
        let target = rel(n, "id")
            .and_then(|rid| presentation.links.get(rid, "slide"))
            .context("Missing or external slide relationship")?;
        deck.slide(target, i, &mut s)
            .with_context(|| format!("PowerPoint slide {}", i + 1))?;
    }
    ensure!(!s.order().is_empty(), "No slides in PowerPoint deck");
    s.data["origin"] = json!("powerpoint");
    s.data["gpuiPptx"] = json!({"width":w,"height":h,"unsupported":deck.work.warnings});
    s.compile()?;
    if deck.art.used() {
        let _ = stage.keep();
    }
    Ok(s)
}

#[cfg(test)]
mod tests;
