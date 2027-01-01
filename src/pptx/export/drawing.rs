use super::*;
use crate::{
    decoration::{Fit, paint},
    widget::Widget,
};
use gpui::{Rgba, rgb};

fn color(c: Rgba, opacity: f32) -> String {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| (v * 255.).round() as u8);
    let a = (c.a * opacity * 100_000.).round().clamp(0., 100_000.) as u32;
    if a == 100_000 {
        format!(r#"<a:srgbClr val="{r:02X}{g:02X}{b:02X}"/>"#)
    } else {
        format!(r#"<a:srgbClr val="{r:02X}{g:02X}{b:02X}"><a:alpha val="{a}"/></a:srgbClr>"#)
    }
}
pub(super) fn solid(c: Rgba, opacity: f32) -> String {
    format!("<a:solidFill>{}</a:solidFill>", color(c, opacity))
}
pub(super) fn align(s: &str) -> &'static str {
    match s {
        "left" | "start" | "flex-start" => "l",
        "right" | "end" | "flex-end" => "r",
        "justify" => "just",
        _ => "ctr",
    }
}
pub(super) fn anchor(s: &str) -> &'static str {
    match s {
        "top" | "start" | "flex-start" => "t",
        "bottom" | "end" | "flex-end" => "b",
        _ => "ctr",
    }
}
fn family(raw: &str) -> Option<&str> {
    let name = raw.split(',').next()?.trim().trim_matches(['\'', '"']);
    (!name.is_empty()
        && name.len() < 128
        && !name.contains(['/', '\\', ':', ';', '{', '}'])
        && !name.starts_with('.'))
    .then_some(name)
}

/// A CSS fragment is never copied into the package. Only the individual
/// supported font properties map to values DrawingML understands.
pub(super) fn run(
    out: &mut String,
    layer: &Layer,
    text: &str,
    style: &str,
    heading: bool,
    opacity: f32,
    work: &mut Work,
) -> Result<()> {
    ensure!(
        text.len() <= MIB && style.len() <= 65536,
        "Oversized PowerPoint text run"
    );
    let [bold, italic] = [
        css(style, "font-weight").map_or(heading || layer.bold, |s| {
            matches!(s, "bold" | "bolder") || s.parse::<u16>().is_ok_and(|v| v >= 600)
        }),
        css(style, "font-style").map_or(layer.italic, |v| matches!(v, "italic" | "oblique")),
    ]
    .map(u8::from);
    let decoration = css(style, "text-decoration")
        .or_else(|| css(style, "text-decoration-line"))
        .unwrap_or("");
    let underline = if decoration.contains("underline") {
        "sng"
    } else {
        "none"
    };
    let strike = if decoration.contains("line-through") {
        "sngStrike"
    } else {
        "noStrike"
    };
    let size = css(style, "font-size")
        .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(layer.size)
        .clamp(6., 400.);
    let size = (size * 50.).round() as u32;
    let name = escape(
        css(style, "font-family")
            .and_then(family)
            .or_else(|| layer.family.as_deref().and_then(family))
            .unwrap_or("Arial"),
    );
    let ink = css(style, "color")
        .and_then(paint)
        .unwrap_or_else(|| rgb(layer.fg));
    let fill = solid(ink, opacity);
    let highlight = css(style, "background-color")
        .and_then(paint)
        .map(|c| format!("<a:highlight>{}</a:highlight>", color(c, opacity)))
        .unwrap_or_default();
    let props = format!(
        r#"<a:rPr sz="{size}" b="{bold}" i="{italic}" u="{underline}" strike="{strike}">{fill}{highlight}<a:latin typeface="{name}"/></a:rPr>"#
    );
    for (i, line) in text.split('\n').enumerate() {
        work.spend(1)?;
        if i > 0 {
            out.push_str("<a:br/>");
        }
        if !line.is_empty() {
            out.push_str("<a:r>");
            out.push_str(&props);
            out.push_str("<a:t>");
            out.push_str(&escape(line));
            out.push_str("</a:t></a:r>");
        }
        check_size(out)?;
    }
    Ok(())
}

fn text_body(layer: &Layer, item: &V, opacity: f32, work: &mut Work) -> Result<String> {
    let vertical = anchor(&layer.vertical);
    let [top, right, bottom, left] = layer.panel.as_ref().map_or([0.; 4], |p| p.padding).map(emu);
    let mut body = format!(
        r#"<p:txBody><a:bodyPr anchor="{vertical}" wrap="square" lIns="{left}" tIns="{top}" rIns="{right}" bIns="{bottom}"><a:normAutofit/></a:bodyPr><a:lstStyle/>"#
    );
    let mut used = false;
    for line in item["lines"].as_array().into_iter().flatten() {
        work.spend(1)?;
        let alignment = align(css(string(&line["align"]), "text-align").unwrap_or(&layer.align));
        body.push_str(&format!(
            r#"<a:p><a:pPr algn="{alignment}"><a:buNone/></a:pPr>"#
        ));
        for span in line["text"].as_array().into_iter().flatten() {
            run(
                &mut body,
                layer,
                string(&span["value"]),
                string(&span["style"]),
                false,
                opacity,
                work,
            )?;
        }
        body.push_str("</a:p>");
        used = true;
    }
    if !used {
        body.push_str("<a:p/>");
    }
    body.push_str("</p:txBody>");
    Ok(body)
}

fn geometry(name: &str, style: &str, layer: &Layer, work: &mut Work) -> &'static str {
    match name {
        "Oval" => "ellipse",
        "Triangle" => "triangle",
        "Star" => "star5",
        "Bubble" => "wedgeRectCallout",
        "Diamond" => "diamond",
        "Arrow" => "rightArrow",
        "Left" => "leftArrow",
        "Hexagon" => "hexagon",
        "Chevron" => "chevron",
        "Pentagon" => "pentagon",
        "Slant" => "parallelogram",
        _ => {
            if let Some(clip) = css(style, "clip-path").filter(|s| *s != "none") {
                if clip.starts_with("ellipse(") || clip.starts_with("circle(") {
                    return "ellipse";
                }
                work.warn("custom outlines simplified");
            }
            if layer
                .panel
                .as_ref()
                .is_some_and(|p| p.corners.iter().any(|&v| v > 0.))
            {
                "roundRect"
            } else {
                "rect"
            }
        }
    }
}

// Native preset ramps use solid hexadecimal stops with explicit percentages.
fn gradient(raw: &str, opacity: f32) -> Option<String> {
    let (kind, parameters) = raw.strip_suffix(')')?.split_once('(')?;
    let mut parts = parameters.split(',').map(str::trim);
    let heading = parts.next()?;
    let direction=match kind {
        "linear-gradient"=>{
            let degrees=heading.strip_suffix("deg")?.parse::<f32>().ok()?;
            if !degrees.is_finite(){return None;}
            let angle=((degrees-90.).rem_euclid(360.)*60000.).round() as u32;
            format!(r#"<a:lin ang="{angle}" scaled="0"/>"#)
        }
        "radial-gradient" if heading=="circle"=>r#"<a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>"#.into(),
        _=>return None
    };
    let mut stops = vec![];
    for part in parts {
        let (ink, pct) = part.rsplit_once(' ')?;
        let at = pct.strip_suffix('%')?.parse::<f32>().ok()?;
        if !(0.0..=100.0).contains(&at) || stops.len() >= 16 {
            return None;
        }
        let pos = (at * 1000.).round() as u32;
        stops.push(format!(
            r#"<a:gs pos="{pos}">{}</a:gs>"#,
            color(paint(ink)?, opacity)
        ));
    }
    (stops.len() >= 2).then(|| {
        format!(
            "<a:gradFill><a:gsLst>{}</a:gsLst>{direction}</a:gradFill>",
            stops.concat()
        )
    })
}

fn shape(
    id: usize,
    layer: &Layer,
    item: &V,
    include_text: bool,
    opacity: f32,
    turn: Option<rotation::Orientation>,
    work: &mut Work,
) -> Result<Option<String>> {
    let style = string(&item["style"]);
    ensure!(style.len() <= 65536, "Oversized shape properties");
    let panel = layer.panel.as_deref();
    if panel.is_some_and(|p| p.shadow.is_some()) {
        work.warn("shadows omitted");
    }
    let background = css(style, "background-image")
        .or_else(|| css(style, "background-color"))
        .or_else(|| css(style, "background"));
    let fill = background.and_then(|v| {
        if let Some(c) = paint(v) {
            return (c.a > 0.).then(|| solid(c, opacity));
        }
        if let Some(gradient) = gradient(v, opacity) {
            return Some(gradient);
        }
        if v != "none" {
            work.warn("complex fills omitted");
        }
        None
    });
    let stroke = panel.and_then(|p| p.stroke);
    let text = include_text && !layer.text.is_empty();
    if !text && fill.is_none() && stroke.is_none() {
        return Ok(None);
    }
    let preset = geometry(string(&item["gpuiShape"]), style, layer, work);
    let textbox = u8::from(text && fill.is_none() && stroke.is_none());
    let transform = rotation::drawing(
        layer
            .crop
            .as_deref()
            .and_then(|c| c.bounds(layer.bounds))
            .unwrap_or(layer.bounds),
        turn,
    );
    let fill = fill.unwrap_or_else(|| "<a:noFill/>".into());
    let line = if let Some((width, ink)) = stroke {
        let dash = match css(style, "border-style") {
            Some("dashed") => "dash",
            Some("dotted") => "dot",
            _ => "solid",
        };
        format!(
            r#"<a:ln w="{}">{}<a:prstDash val="{dash}"/></a:ln>"#,
            emu(width),
            solid(ink, opacity)
        )
    } else {
        "<a:ln><a:noFill/></a:ln>".into()
    };
    let body = if text {
        text_body(layer, item, opacity, work)?
    } else {
        String::new()
    };
    Ok(Some(format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Shape {id}"/><p:cNvSpPr txBox="{textbox}"/><p:nvPr/></p:nvSpPr>
<p:spPr>{transform}<a:prstGeom prst="{preset}"><a:avLst/></a:prstGeom>{fill}{line}</p:spPr>{body}</p:sp>"#
    )))
}

struct Slide {
    xml: String,
    links: String,
    id: usize,
}
impl Slide {
    fn picture(
        &mut self,
        pic: pictures::Image,
        bounds: [f32; 4],
        fit: Fit,
        opacity: f32,
        inner: Option<[f32; 4]>,
        turn: Option<rotation::Orientation>,
    ) {
        if let Some(xml) = pic.picture(self.id, bounds, fit, opacity, inner, turn) {
            self.links.push_str(&pic.link(self.id));
            self.xml.push_str(&xml);
            self.id += 1;
        }
    }
}

impl Deck<'_> {
    pub(super) async fn slide(
        &mut self,
        show: &Show,
        cue: &Cue,
        index: usize,
        dest: &Path,
    ) -> Result<()> {
        let name = if cue.group.len() <= 180 && !cue.group.contains(['/', '\\']) {
            escape(&cue.group)
        } else {
            format!("Slide {index}")
        };
        let background = solid(paint(&cue.bg).unwrap_or_else(|| rgb(0)), 1.);
        let mut page = Slide {
            xml: format!(
                r#"<p:sld {NS}><p:cSld name="{name}"><p:bg><p:bgPr>{background}<a:effectLst/></p:bgPr></p:bg>{TREE}"#
            ),
            links: parts::rel(1, "slideLayout", "../slideLayouts/slideLayout1.xml"),
            id: 2,
        };
        if let Some(path) = cue.image.as_deref()
            && let Some(image) = self.image(path, dest).await?
        {
            page.picture(image, [0., 0., 1920., 1080.], Fit::Cover, 1., None, None);
        }
        if cue.motion.is_some() {
            self.work.warn("video omitted");
        }
        let entry = show.options(cue);
        if cue.delay > 0
            || entry["actions"].is_object()
            || !entry["audio"].is_null()
            || entry["transition"]["type"]
                .as_str()
                .is_some_and(|t| t != "none")
        {
            self.work.warn("playback and actions omitted");
        }
        let items = &show.data["slides"][&cue.id]["items"];
        let mut previous = 0;
        for layer in cue.layers.iter() {
            self.work.spend(1)?;
            if layer.item > previous {
                self.work.warn("unsupported items omitted");
            }
            previous = layer.item + 1;
            let source = &items[layer.item];
            let opacity = layer.panel.as_ref().map_or(1., |p| p.opacity);
            if opacity <= 0. || source["hidden"] == true || source["disabled"] == true {
                continue;
            }
            if layer.chords.is_some() {
                self.work.warn("chords omitted");
            }
            if layer.scrolling.is_some()
                || layer.line_reveal
                || layer.click_reveal
                || layer
                    .timing
                    .as_ref()
                    .is_some_and(|t| t.custom.is_some() || t.delays != [0, 0])
            {
                self.work.warn("animation removed");
            }
            if layer.text.contains('{') && layer.text.contains('}') {
                self.work.warn("literal dynamic fields");
            }
            let (viewport, inner) = if let Some(crop) = layer.crop.as_deref() {
                let Some(rect) = crop.bounds(layer.bounds) else {
                    self.work.warn("invalid image crop omitted");
                    continue;
                };
                (rect, crop.inner())
            } else {
                (layer.bounds, None)
            };
            let visible_text =
                layer.editable && layer.image.is_none() && source["type"] != "variable";
            let turn = rotation::Orientation::read(layer, string(&source["style"]), &mut self.work);
            if let Some(xml) = shape(
                page.id,
                layer,
                source,
                visible_text,
                opacity,
                turn,
                &mut self.work,
            )? {
                page.xml.push_str(&xml);
                page.id += 1;
            }
            if let Some(path) = layer.image.as_deref() {
                if let Some(image) = self.image(path, dest).await? {
                    page.picture(image, viewport, layer.fit, opacity, inner, turn);
                }
            } else if let Some(widget) = layer.widget.as_deref() {
                match widget {
                    Widget::Chart(_) => {
                        if let Some((drawing, link)) =
                            self.chart(page.id, layer, source, opacity).await?
                        {
                            page.xml.push_str(&drawing);
                            page.links.push_str(&link);
                            page.id += 1;
                        }
                    }
                    Widget::Table(_) if source["table"]["rows"].is_array() => {
                        table::draw(
                            &mut page.xml,
                            page.id,
                            layer,
                            source,
                            opacity,
                            &mut self.work,
                        )?;
                        page.id += 1;
                    }
                    Widget::Code {
                        size,
                        spans,
                        fg,
                        bg,
                    } => {
                        let pic = self.qr(*size, spans, *fg, *bg).await?;
                        page.picture(pic, layer.bounds, Fit::Contain, opacity, None, None);
                    }
                    _ => self.work.warn("live or custom widgets omitted"),
                }
            } else if !visible_text && !source["gpuiShape"].is_string() {
                self.work.warn("unsupported items omitted");
            }
            check_size(&page.xml)?;
        }
        if items.as_array().is_some_and(|a| a.len() > previous) {
            self.work.warn("unsupported items omitted");
        }
        page.xml.push_str(
            "</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        );
        self.xml(format!("ppt/slides/slide{index}.xml"), &page.xml)
            .await?;
        self.xml(
            format!("ppt/slides/_rels/slide{index}.xml.rels"),
            &parts::rels(&page.links),
        )
        .await
    }
}
