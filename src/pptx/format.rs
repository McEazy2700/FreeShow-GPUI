use super::*;

pub(super) type Palette = HashMap<String, u32>;
fn rgb(n: Node<'_>, colors: &Palette) -> Option<u32> {
    let raw = match n.tag_name().name() {
        "srgbClr" => u32::from_str_radix(n.attribute("val")?, 16).ok()?,
        "sysClr" => u32::from_str_radix(n.attribute("lastClr")?, 16).ok()?,
        "schemeClr" => {
            let k = match n.attribute("val")? {
                "tx1" => "dk1",
                "tx2" => "dk2",
                "bg1" => "lt1",
                "bg2" => "lt2",
                k => k,
            };
            colors.get(k).copied().or(match k {
                "dk1" => Some(0),
                "lt1" => Some(0xffffff),
                _ => None,
            })?
        }
        _ => return None,
    };
    let mut parts = raw.to_be_bytes();
    for effect in n.children().filter(|n| n.is_element()) {
        let f = num(effect, "val", 100000.) / 100000.;
        for v in &mut parts[1..] {
            let c = *v as f64;
            let result = match effect.tag_name().name() {
                "lumMod" | "shade" => c * f,
                "lumOff" => c + 255. * f,
                "tint" => c * f + 255. * (1. - f),
                _ => c,
            };
            *v = result.round().clamp(0., 255.) as u8;
        }
    }
    Some(u32::from_be_bytes(parts) & 0xffffff)
}
pub(super) fn fill(n: Node<'_>, palette: &Palette) -> Option<u32> {
    let ink = n.children().find(|v| v.is_element())?;
    let a = child(ink, "alpha").map_or(255, |n| {
        (num(n, "val", 100000.) * 255. / 100000.).clamp(0., 255.) as u32
    });
    Some((rgb(ink, palette)? << 8) | a)
}
pub(super) fn theme(package: &Package, part: Option<&Part<'_>>) -> Result<Palette> {
    let mut colors = Palette::new();
    if let Some(path) = part.and_then(|p| p.links.path("theme")) {
        let doc = package.xml(path)?;
        if let Some(map) = desc(doc.root_element(), "clrScheme") {
            for key in map.children().filter(|n| n.is_element()) {
                if let Some(c) = key.children().find_map(|n| rgb(n, &colors)) {
                    colors.insert(key.tag_name().name().into(), c);
                }
            }
        }
    }
    Ok(colors)
}

#[derive(Clone, Default)]
pub(super) struct Font {
    size: Option<f64>,
    color: Option<u32>,
    family: Option<String>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}
impl Font {
    pub fn update(&mut self, props: Option<Node<'_>>, colors: &Palette) {
        let Some(n) = props else {
            return;
        };
        if n.attribute("sz").is_some() {
            self.size = Some(num(n, "sz", 2400.).clamp(100., 40000.));
        }
        if let Some(color) = child(n, "solidFill").and_then(|v| fill(v, colors)) {
            self.color = Some(color >> 8);
        }
        if let Some(face) = child(n, "latin")
            .and_then(|v| v.attribute("typeface"))
            .filter(|s| !s.starts_with('+') && !s.contains([';', ':', '{', '}']) && s.len() < 128)
        {
            self.family = Some(face.into());
        }
        if let Some(b) = n.attribute("b") {
            self.bold = on(b);
        }
        if let Some(i) = n.attribute("i") {
            self.italic = on(i);
        }
        if let Some(u) = n.attribute("u") {
            self.underline = u != "none";
        }
        if let Some(s) = n.attribute("strike") {
            self.strike = s != "noStrike";
        }
    }
    fn css(&self, title: bool, scale: f64) -> String {
        let size = self.size.unwrap_or(if title { 4000. } else { 2400. }) * 127. * scale;
        let mut css = format!(
            "font-size:{:.2}px;color:#{:06x};font-weight:{};font-style:{};",
            size.clamp(12., 400.),
            self.color.unwrap_or(0),
            if self.bold { "bold" } else { "normal" },
            if self.italic { "italic" } else { "normal" }
        );
        if let Some(face) = &self.family {
            css.push_str(&format!("font-family:{face};"));
        }
        if self.underline || self.strike {
            css.push_str(&format!(
                "text-decoration:{} {};",
                if self.underline { "underline" } else { "" },
                if self.strike { "line-through" } else { "" }
            ));
        }
        css
    }
}
fn alignment(n: Node<'_>) -> Option<&'static str> {
    match n.attribute("algn")? {
        "ctr" => Some("center"),
        "r" => Some("right"),
        _ => Some("left"),
    }
}
pub(super) fn placeholder(shape: Node<'_>) -> Option<Node<'_>> {
    shape
        .children()
        .find(|c| {
            matches!(
                c.tag_name().name(),
                "nvSpPr" | "nvPicPr" | "nvGraphicFramePr"
            )
        })
        .and_then(|n| desc(n, "ph"))
}
#[derive(Default, Clone)]
pub(super) struct DefaultBox {
    pub rect: Option<Placement>,
    pub font: Font,
    pub align: Option<&'static str>,
    pub vertical: Option<&'static str>,
}
pub(super) fn ph_kind(shape: Node<'_>) -> &str {
    placeholder(shape)
        .and_then(|p| p.attribute("type"))
        .unwrap_or("obj")
}
fn anchor(n: Node<'_>) -> Option<&'static str> {
    match n.attribute("anchor")? {
        "ctr" => Some("center"),
        "b" => Some("flex-end"),
        _ => Some("flex-start"),
    }
}
pub(super) fn inherited(shape: Node<'_>, defs: &HashMap<String, DefaultBox>) -> DefaultBox {
    let Some(ph) = placeholder(shape) else {
        return DefaultBox::default();
    };
    let kind = ph_kind(shape);
    ph.attribute("idx")
        .and_then(|k| defs.get(k))
        .or_else(|| defs.get(kind))
        .or_else(|| match kind {
            "ctrTitle" => defs.get("title"),
            "obj" | "subTitle" => defs.get("body"),
            _ => None,
        })
        .cloned()
        .unwrap_or_default()
}
pub(super) fn register_defaults(
    shape: Node<'_>,
    rect: Option<Placement>,
    defs: &mut HashMap<String, DefaultBox>,
    colors: &Palette,
) {
    let Some(ph) = placeholder(shape) else { return };
    let mut defaults = inherited(shape, defs);
    defaults.rect = rect.or(defaults.rect);
    if let Some(body) = child(shape, "txBody") {
        if let Some(n) = child(body, "bodyPr") {
            defaults.vertical = anchor(n).or(defaults.vertical);
        }
        if let Some(n) = desc(body, "lvl1pPr") {
            defaults.align = alignment(n).or(defaults.align);
            defaults.font.update(child(n, "defRPr"), colors);
        }
    }
    if let Some(k) = ph.attribute("idx") {
        defs.insert(k.into(), defaults.clone());
    }
    defs.insert(ph_kind(shape).into(), defaults);
}
pub(super) fn text_box(
    body: Node<'_>,
    place: Placement,
    base: DefaultBox,
    title: bool,
    scale: f64,
    colors: &Palette,
    work: &mut Work,
) -> Result<Option<V>> {
    let bounds = place.rect;
    let props = child(body, "bodyPr");
    let inset = |key: &str, d: f64| props.map_or(d, |n| num(n, key, d)) * scale;
    let l = inset("lIns", 91440.);
    let r = inset("rIns", 91440.);
    let t = inset("tIns", 45720.);
    let b = inset("bIns", 45720.);
    let rect = Rect {
        x: bounds.x + l,
        y: bounds.y + t,
        w: (bounds.w - l - r).max(1.),
        h: (bounds.h - t - b).max(1.),
    };
    let vertical = props
        .and_then(anchor)
        .or(base.vertical)
        .unwrap_or("flex-start");
    let mut lines = vec![];
    let mut first = None;
    let mut content = false;
    for (index, p) in body.children().filter(|n| n.has_tag_name("p")).enumerate() {
        work.spend(1)?;
        let pp = child(p, "pPr");
        let level = pp.map_or(0., |n| num(n, "lvl", 0.)).clamp(0., 8.) as u8 + 1;
        let list = child(body, "lstStyle").and_then(|s| child(s, &format!("lvl{level}pPr")));
        let align = pp
            .and_then(alignment)
            .or_else(|| list.and_then(alignment))
            .or(base.align)
            .unwrap_or("left");
        first.get_or_insert(align);
        let mut normal = base.font.clone();
        for n in [list, pp].into_iter().flatten() {
            normal.update(child(n, "defRPr"), colors);
        }
        let mut spans = vec![];
        if let Some(style) = pp {
            let bullet = if let Some(b) = child(style, "buChar") {
                format!("{} ", b.attribute("char").unwrap_or("•"))
            } else if child(style, "buAutoNum").is_some() {
                format!("{}. ", index + 1)
            } else {
                String::new()
            };
            if !bullet.is_empty() {
                spans.push(json!({"value":bullet,"style":normal.css(title,scale)}));
            }
        }
        for run in p.children().filter(|n| n.is_element()) {
            if run.has_tag_name("br") {
                work.spend(1)?;
                lines.push(json!({"text":std::mem::take(&mut spans),"align":format!("text-align:{align};")}));
                continue;
            }
            if !matches!(run.tag_name().name(), "r" | "fld") {
                continue;
            }
            let raw = child(run, "t").and_then(|n| n.text()).unwrap_or("");
            if raw.is_empty() {
                continue;
            }
            content = true;
            work.spend(1)?;
            let mut font = normal.clone();
            font.update(child(run, "rPr"), colors);
            spans.push(json!({"value":raw,"style":font.css(title,scale)}));
        }
        lines.push(json!({"text":spans,"align":format!("text-align:{align};")}));
    }
    if !content {
        return Ok(None);
    }
    let rect = place.text(rect, props, work);
    if rect.turned()
        && lines
            .iter()
            .flat_map(|line| line["text"].as_array().into_iter().flatten())
            .map(|run| run["value"].as_str().map_or(0, str::len))
            .sum::<usize>()
            .saturating_add(lines.len() - 1)
            > 4096
    {
        work.warn("long text may render upright");
    }
    Ok(Some(
        json!({"style":rect.css(),"align":format!("align-items:{vertical};text-align:{};",first.unwrap_or("left")),"lines":lines}),
    ))
}
