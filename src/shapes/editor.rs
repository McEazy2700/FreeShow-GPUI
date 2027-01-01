//! Shapes are ordinary FreeShow boxes. This keeps text, chords, timing,
//! grouping and user-defined item properties available to existing tools.
use crate::{
    Cmd, Desk, col,
    decoration::Panel,
    formatting::css_set,
    row,
    show::{Cue, Show, css, id, make_item, string},
    ui::button,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, prelude::*, px, rgb};
use serde_json::{Value as V, json};

pub(super) const PRESETS: &[(&str, &str, &str)] = &[
    ("Box", "rect", "none"),
    ("Oval", "ellipse", "ellipse(50% 50% at 50% 50%)"),
    ("Triangle", "triangle", "polygon(50% 0%,100% 100%,0% 100%)"),
    (
        "Star",
        "star5",
        "polygon(50% 0%,61.8% 38.2%,100% 38.2%,69.1% 61.8%,80.9% 100%,50% 76.4%,19.1% 100%,30.9% 61.8%,0% 38.2%,38.2% 38.2%)",
    ),
    (
        "Bubble",
        "wedgeRectCallout",
        "polygon(0% 0%,100% 0%,100% 78%,38% 78%,17% 100%,21% 78%,0% 78%)",
    ),
    (
        "Diamond",
        "diamond",
        "polygon(50% 0%,100% 50%,50% 100%,0% 50%)",
    ),
    (
        "Arrow",
        "rightArrow",
        "polygon(0% 25%,60% 25%,60% 0%,100% 50%,60% 100%,60% 75%,0% 75%)",
    ),
    (
        "Left",
        "leftArrow",
        "polygon(0% 50%,40% 0%,40% 25%,100% 25%,100% 75%,40% 75%,40% 100%)",
    ),
    (
        "Hexagon",
        "hexagon",
        "polygon(25% 0%,75% 0%,100% 50%,75% 100%,25% 100%,0% 50%)",
    ),
    (
        "Chevron",
        "chevron",
        "polygon(0% 0%,70% 0%,100% 50%,70% 100%,0% 100%,30% 50%)",
    ),
    (
        "Pentagon",
        "pentagon",
        "polygon(50% 0%,100% 38%,81% 100%,19% 100%,0% 38%)",
    ),
    (
        "Slant",
        "parallelogram",
        "polygon(25% 0%,100% 0%,75% 100%,0% 100%)",
    ),
];
const COLORS: [u32; 7] = [
    0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x3464d1, 0x159f86, 0x090918,
];
const GRADIENTS: &[(&str, &str)] = &[
    (
        "Dusk",
        "linear-gradient(120deg,#ff8054 0%,#c12f6a 62%,#a7132d 100%)",
    ),
    ("Ocean", "linear-gradient(145deg,#008c90 0%,#193282 100%)"),
    (
        "Glow",
        "radial-gradient(circle,#4998d4 10%,#7a2ad5 50%,#a808aa 90%)",
    ),
];
const BORDERS: [&str; 9] = [
    "none", "solid", "dashed", "dotted", "double", "inset", "outset", "groove", "ridge",
];
const CORNERS: [&str; 4] = [
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
];

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Toggle,
    Preset(usize),
    Fill(Option<u32>),
    Gradient(usize),
    Border(&'static str),
    Stroke(u32),
    Width(i16),
    Radius(Option<usize>, i16),
    Padding(i16),
    Opacity(i8),
    Shadow(&'static str),
    ShadowAdjust(usize, i16),
    ShadowInk(u32),
}
fn remove(v: &mut V, keys: &[&str]) {
    let mut out = String::new();
    for s in string(v).split(';').filter(|s| !s.is_empty()) {
        if !s
            .split_once(':')
            .is_some_and(|(k, _)| keys.contains(&k.trim()))
        {
            out.push_str(s);
            out.push(';');
        }
    }
    *v = json!(out);
}
fn create(index: usize, ink: u32, rect: &str) -> V {
    let (name, _, clip) = PRESETS[index];
    let mut item = make_item("");
    item["id"] = json!(id());
    item["type"] = json!("text");
    item["gpuiShape"] = json!(name);
    item["style"] = json!(format!(
        "{rect};background-color:#{ink:08x};clip-path:{clip};"
    ));
    item
}
pub(crate) fn powerpoint(kind: &str, ink: u32, rect: &str) -> Option<V> {
    let idx = PRESETS.iter().position(|p| p.1 == kind)?;
    if matches!(kind, "rect" | "ellipse" | "triangle" | "diamond") {
        return None;
    }
    Some(create(idx, ink, rect))
}
pub(crate) fn box_name(v: &V, n: usize) -> String {
    let kind = string(&v["gpuiShape"]);
    let label = if PRESETS.iter().any(|p| p.0 == kind) {
        kind
    } else {
        "Text"
    };
    format!("{label} {}", n + 1)
}
pub(crate) fn append(show: &mut Show, cue: &Cue) -> Result<usize> {
    crate::position::validate(show, cue)?;
    let value = &mut show.data["slides"][&cue.id]["items"];
    if value.is_null() {
        *value = json!([]);
    }
    let items = value.as_array_mut().context("Invalid slide items")?;
    ensure!(items.len() < 1024, "Too many layers in this slide");
    items.push(create(
        0,
        0x3464d1ff,
        "left:640px;top:360px;width:640px;height:360px",
    ));
    Ok(cue
        .layers
        .iter()
        .filter(|l| l.editable && l.image.is_none())
        .count())
}
pub(crate) fn order(show: &mut Show, cue: &Cue, item: usize, front: bool) -> Result<usize> {
    crate::position::validate(show, cue)?;
    let items = show.data["slides"][&cue.id]["items"]
        .as_array_mut()
        .context("Missing items")?;
    ensure!(
        item < items.len()
            && crate::position::writable(&items[item])
            && items[item]["lines"].is_array(),
        "Select an unlocked box"
    );
    let entry = items.remove(item);
    if front {
        items.push(entry);
        Ok(cue
            .layers
            .iter()
            .filter(|l| l.editable && l.image.is_none())
            .count()
            .saturating_sub(1))
    } else {
        items.insert(0, entry);
        Ok(0)
    }
}
pub(super) fn change(item: &mut V, bounds: [f32; 4], action: Action) -> Result<()> {
    use Action::*;
    ensure!(
        item["lines"].is_array() && crate::position::writable(item),
        "Select an unlocked text box or shape"
    );
    let panel = Panel::read(string(&item["style"]), bounds);
    let style = &mut item["style"];
    let width = panel.as_ref().and_then(|p| p.stroke).map_or(0., |s| s.0);
    match action {
        Toggle => (),
        Preset(i) => {
            let (label, _, clip) = PRESETS.get(i).context("Unknown shape")?;
            css_set(style, "clip-path", clip);
            remove(style, &CORNERS);
            remove(style, &["border-radius"]);
            if css(string(style), "background-color").is_none()
                && css(string(style), "background").is_none()
                && css(string(style), "background-image").is_none()
                && width <= 0.
            {
                css_set(style, "background-color", "#3464d1");
            }
            item["gpuiShape"] = json!(label);
        }
        Fill(_) | Gradient(_) => {
            let value = match action {
                Gradient(i) => GRADIENTS.get(i).context("Unknown gradient")?.1.to_owned(),
                Fill(Some(c)) => format!("#{c:06x}"),
                _ => "transparent".to_owned(),
            };
            remove(
                style,
                &["background", "background-color", "background-image"],
            );
            css_set(
                style,
                if matches!(action, Gradient(_)) {
                    "background"
                } else {
                    "background-color"
                },
                &value,
            );
        }
        Stroke(_) | Border(_) | Width(_) => {
            let original = css(string(style), "border-style")
                .or_else(|| {
                    css(string(style), "border")
                        .and_then(|v| v.split_whitespace().find(|s| BORDERS.contains(s)))
                })
                .unwrap_or("solid");
            let pattern = match action {
                Border(s) => s,
                _ if original == "none" || original == "hidden" => "solid",
                _ => original,
            }
            .to_owned();
            let width = match action {
                Width(delta) => (width + delta as f32).clamp(0., 200.),
                _ if width == 0. => 6.,
                _ => width,
            };
            let color = match action {
                Stroke(c) => format!("#{c:06x}"),
                _ => css(string(style), "border-color")
                    .map(str::to_owned)
                    .or_else(|| {
                        panel.as_ref()?.stroke.map(|(_, c)| {
                            format!(
                                "rgba({},{},{},{})",
                                (c.r * 255.).round(),
                                (c.g * 255.).round(),
                                (c.b * 255.).round(),
                                c.a
                            )
                        })
                    })
                    .unwrap_or_else(|| "#ffffff".to_owned()),
            };
            remove(style, &["border"]);
            css_set(style, "border-width", &format!("{width}px"));
            css_set(style, "border-style", &pattern);
            css_set(style, "border-color", &color);
        }
        Radius(index, delta) => {
            let mut corners = panel.as_ref().map_or([0.; 4], |p| p.corners);
            for (i, r) in corners.iter_mut().enumerate() {
                if index.is_none_or(|j| j == i) {
                    *r = (*r + delta as f32).clamp(0., bounds[2].min(bounds[3]) * 0.5);
                }
            }
            remove(style, &CORNERS);
            css_set(
                style,
                "border-radius",
                &corners.map(|r| format!("{r}px")).join(" "),
            );
        }
        Padding(delta) => {
            let pad = panel.as_ref().map_or([0.; 4], |p| p.padding);
            remove(
                style,
                &[
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                ],
            );
            css_set(
                style,
                "padding",
                &pad.map(|r| format!("{}px", (r + delta as f32).clamp(0., 1000.)))
                    .join(" "),
            );
        }
        Opacity(delta) => {
            let pct = panel.as_ref().map_or(100., |p| p.opacity * 100.);
            css_set(
                style,
                "opacity",
                &format!("{}", (pct.round() + delta as f32).clamp(0., 100.) / 100.),
            );
        }
        Shadow(value) => css_set(style, "box-shadow", value),
        ShadowAdjust(_, _) | ShadowInk(_) => {
            let p = panel.context("Choose a shadow first")?;
            let (mut dims, mut ink) = p.shadow.context("Choose a shadow first")?;
            match action {
                ShadowAdjust(i, delta) => {
                    ensure!(i < 4, "Select a valid shadow property");
                    let (min, max) =
                        [(-1000., 1000.), (-1000., 1000.), (0., 300.), (-100., 100.)][i];
                    dims[i] = (dims[i] + delta as f32).clamp(min, max);
                }
                ShadowInk(color) => {
                    ink = gpui::Rgba {
                        a: ink.a,
                        ..rgb(color)
                    }
                }
                _ => (),
            }
            css_set(
                style,
                "box-shadow",
                &format!(
                    "{}{} rgba({},{},{},{})",
                    if p.inset { "inset " } else { "" },
                    dims.map(|v| format!("{v}px")).join(" "),
                    (ink.r * 255.).round(),
                    (ink.g * 255.).round(),
                    (ink.b * 255.).round(),
                    ink.a
                ),
            );
        }
    }
    Ok(())
}

impl Desk {
    pub(crate) fn shape_command(&mut self, action: Action) -> Result<()> {
        ensure!(
            self.page == "Edit" && self.editor.table.is_none(),
            "Select a text box or shape"
        );
        if matches!(action, Action::Toggle) {
            self.editor.shape_tools = !self.editor.shape_tools;
            return Ok(());
        }
        let e = &self.editor;
        crate::position::validate(self.show(), &e.cue)?;
        let mut item = e.inline.clone().unwrap_or_else(|| {
            self.show().data["slides"][&e.cue.id]["items"][e.style.item].clone()
        });
        if item.is_null() {
            item = make_item("");
        }
        change(&mut item, e.style.bounds, action)?;
        self.editor.style.panel = Panel::read(string(&item["style"]), e.style.bounds);
        self.editor.inline = Some(item);
        self.editor.styled = true;
        Ok(())
    }
    pub(crate) fn shape_controls(&self, cx: &Context<Self>) -> Div {
        use Action::*;
        let b = |label: &str, action| {
            button(cx, "", label.to_owned(), Cmd::Shape(action))
                .px_1()
                .h(px(25.))
        };
        let mut content = col().gap_1().flex_none().child(
            b(
                if self.editor.shape_tools {
                    "− Shape and fill"
                } else {
                    "+ Shape and fill"
                },
                Toggle,
            )
            .text_color(crate::theme::chrome(0xff54b0)),
        );
        if !self.editor.shape_tools {
            return content;
        }
        let palette = |outline| {
            row().gap_1().children(COLORS.map(|c| {
                b("", if outline { Stroke(c) } else { Fill(Some(c)) })
                    .size(px(21.))
                    .bg(rgb(c))
            }))
        };
        let line = || row().flex_none().flex_wrap().gap_1();
        let step = |label: String, minus, plus| {
            row()
                .justify_between()
                .flex_none()
                .child(b("−", minus))
                .child(label)
                .child(b("+", plus))
        };
        let p = self.editor.style.panel.as_ref();
        let opacity = p.map_or(1., |p| p.opacity) * 100.;
        let width = p.and_then(|p| p.stroke).map_or(0., |s| s.0);
        let corners = p.map_or([0.; 4], |p| p.corners);
        content = content
            .child(line().children(PRESETS.iter().enumerate().map(|(i, p)| b(p.0, Preset(i)))))
            .child(
                line()
                    .child(button(cx, "", "Send back", Cmd::ShapeOrder(false)).px_1())
                    .child(button(cx, "", "Bring front", Cmd::ShapeOrder(true)).px_1()),
            )
            .child("Fill")
            .child(palette(false))
            .child(
                line().child(b("Clear", Fill(None))).children(
                    GRADIENTS
                        .iter()
                        .enumerate()
                        .map(|(i, g)| b(g.0, Gradient(i))),
                ),
            )
            .child(step(
                format!("Opacity {opacity:.0}%"),
                Opacity(-10),
                Opacity(10),
            ))
            .child(step(format!("Border {width:.0} px"), Width(-2), Width(2)))
            .child(palette(true))
            .child(line().children(BORDERS.map(|v| b(v, Border(v)))))
            .child(step("Padding".into(), Padding(-8), Padding(8)));
        let source = self.editor.inline.as_ref().unwrap_or(
            &self.show().data["slides"][&self.editor.cue.id]["items"][self.editor.style.item],
        );
        if matches!(
            css(string(&source["style"]), "clip-path"),
            None | Some("none")
        ) {
            content = content
                .child(step("Corners".into(), Radius(None, -12), Radius(None, 12)))
                .children(
                    ["Top left", "Top right", "Bottom right", "Bottom left"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| {
                            step(
                                format!("{} {:.0}", label, corners[i]),
                                Radius(Some(i), -12),
                                Radius(Some(i), 12),
                            )
                        }),
                );
        }
        content = content.child("Shadow").child(
            line()
                .child(b("None", Shadow("none")))
                .child(b("Drop", Shadow("12px 16px 24px 2px #00000088")))
                .child(b("Inset", Shadow("inset 8px 10px 26px 2px #00000099")))
                .child(b("Glow", Shadow("0px 0px 32px 10px #ffffffaa"))),
        );
        if let Some((dims, _)) = p.and_then(|p| p.shadow) {
            content = content
                .child(
                    row()
                        .gap_1()
                        .children(COLORS.map(|c| b("", ShadowInk(c)).size(px(21.)).bg(rgb(c)))),
                )
                .children(
                    ["Offset X", "Offset Y", "Blur", "Spread"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, label)| {
                            step(
                                format!("{} {:.0}", label, dims[i]),
                                ShadowAdjust(i, -2),
                                ShadowAdjust(i, 2),
                            )
                        }),
                );
        }
        content
    }
}
