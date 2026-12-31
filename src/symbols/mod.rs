//! FreeShow slide icons. Rasterized by GPUI at a bounded set of resolutions,
//! including monochrome custom SVG geometry. No URI resolution or scripts.
use crate::{
    Cmd, Desk, Field, Input, V, Window, col, field,
    formatting::css_set,
    row,
    show::{Layer, css, string},
    theme,
    ui::button,
    value,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, SharedString, Transformation, div, prelude::*, px, rgb, size, svg};
use std::{borrow::Cow, sync::OnceLock};
mod geometry;
#[cfg(test)]
mod tests;
const PREFIX: &str = "freeshow-pictogram:";
const CUSTOM: &str = "freeshow-custom:";
type Entry = (String, String, String);
fn icons() -> &'static [Entry] {
    static LIB: OnceLock<Vec<Entry>> = OnceLock::new();
    LIB.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/pictograms.json")).expect("bundled icons")
    })
}
fn asset(name: &str) -> String {
    format!("{PREFIX}{name}")
}
pub fn load(path: &str) -> Option<Cow<'static, [u8]>> {
    if let Some(name) = path.strip_prefix(PREFIX) {
        let (_, _, svg) = icons().iter().find(|(id, _, _)| id == name)?;
        Some(Cow::Borrowed(svg.as_bytes()))
    } else {
        let svg = path.strip_prefix(CUSTOM)?;
        geometry::checked(svg).map(|s| Cow::Owned(s.into_bytes()))
    }
}
#[derive(Debug)]
pub struct Symbol(SharedString);
impl Symbol {
    pub fn read(v: &V) -> Option<Self> {
        let custom = string(&v["customSvg"]);
        if !custom.is_empty() {
            geometry::checked(custom)?;
            return Some(Self(format!("{CUSTOM}{custom}").into()));
        }
        let name = string(&v["id"]);
        icons()
            .iter()
            .any(|(id, _, _)| id == name)
            .then(|| Self(asset(name).into()))
    }
    pub fn render(&self, l: &Layer, view: Div, width: f32) -> Div {
        let side = l.bounds[2].min(l.bounds[3]) * width / 1920.;
        if side < 1. {
            return view;
        }
        // Repeated resizing should not allocate a new atlas entry for each pixel.
        let baseline = side.ceil().clamp(16., 512.) as usize;
        let snap = baseline.next_power_of_two() as f32;
        let ratio = side / snap;
        let icon = svg()
            .path(self.0.clone())
            .flex_none()
            .size(px(snap))
            .text_color(rgb(l.fg))
            .with_transformation(Transformation::scale(size(ratio, ratio)));
        view.justify_center().items_center().child(icon)
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Insert(usize),
    Paste,
    Delete(usize),
    Move(usize, i16, i16),
    Size(usize, i16),
    Color(usize, u32),
}
pub fn apply(items: &mut Vec<V>, change: Change, custom: &str) -> Result<()> {
    use Change::*;
    let i = match change {
        Insert(n) | Move(n, _, _) | Color(n, _) | Delete(n) | Size(n, _) => n,
        Paste => 0,
    };
    if matches!(change, Insert(_) | Paste) {
        let (id, color, svg) = if matches!(change, Paste) {
            ensure!(
                geometry::checked(custom).is_some(),
                "Paste a simple SVG with a viewBox and only vector geometry"
            );
            (crate::show::id(), "#ffffff", Some(custom))
        } else {
            let (name, color, _) = icons().get(i).context("No such icon")?;
            (name.clone(), color.as_str(), None)
        };
        let style = format!("left:810px;top:390px;width:300px;height:300px;color:{color};");
        let mut v = serde_json::json!({"type":"icon","id":id,"style":style});
        if let Some(svg) = svg {
            v["customSvg"] = V::String(svg.to_owned())
        }
        items.push(v);
        return Ok(());
    }
    let item = items
        .get_mut(i)
        .filter(|v| v["type"] == "icon" && v["locked"] != true)
        .context("Select an unlocked icon")?;
    let l = Layer::read(i, item);
    let [x, y, w, h] = l.bounds;
    let set = |item: &mut V, key: &str, n: f32| css_set(&mut item["style"], key, &format!("{n}px"));
    match change {
        Delete(_) => {
            items.remove(i);
        }
        Color(_, c) => css_set(&mut item["style"], "color", &format!("#{c:06x}")),
        Move(_, dx, dy) => {
            set(item, "left", (x + dx as f32).clamp(20. - w, 1900.));
            set(item, "top", (y + dy as f32).clamp(20. - h, 1060.));
        }
        Size(_, delta) => {
            let side = (w.min(h) + delta as f32).clamp(24., 1080.);
            set(item, "width", side);
            set(item, "height", side);
            set(
                item,
                "left",
                (x + (w - side) * 0.5).clamp(20. - side, 1900.),
            );
            set(item, "top", (y + (h - side) * 0.5).clamp(20. - side, 1060.));
        }
        _ => unreachable!(),
    }
    Ok(())
}
#[derive(Default)]
pub struct Panel {
    first: usize,
    custom: Option<Field>,
}
const PAGE: usize = 18;
impl Desk {
    pub fn page_symbols(&mut self, delta: i32, w: &mut Window, cx: &mut Context<Self>) {
        self.symbols
            .custom
            .get_or_insert_with(|| field("", "Paste monochrome SVG", 2, w, cx));
        let len = icons().len().div_ceil(PAGE);
        self.symbols.first = ((self.symbols.first as i32 / PAGE as i32 + delta)
            .rem_euclid(len as i32) as usize)
            * PAGE;
    }
    pub fn symbol_text(&self, cx: &Context<Self>) -> String {
        self.symbols
            .custom
            .as_ref()
            .map_or_else(String::new, |f| value(f, cx))
    }
    pub fn symbol_tools(&self, cx: &Context<Self>) -> Div {
        use Change::*;
        let mut body = col().flex_none().gap_1().child(button(
            cx,
            "add",
            if self.symbols.custom.is_some() {
                "Hide icon library"
            } else {
                "Add icon"
            },
            Cmd::Icons(0),
        ));
        if let Some(f) = &self.symbols.custom {
            let start = self.symbols.first;
            let end = icons().len().min(start + PAGE);
            body = body
                .child(
                    row()
                        .justify_between()
                        .child(button(cx, "", "‹", Cmd::Icons(-1)))
                        .child(format!("{}–{} of {}", start + 1, end, icons().len()))
                        .child(button(cx, "", "›", Cmd::Icons(1))),
                )
                .child(row().flex_wrap().children((start..end).map(|i| {
                    let (name, color, _) = &icons()[i];
                    button(cx, "", "", Cmd::Symbol(Insert(i)))
                        .p_0()
                        .size(px(31.))
                        .child(
                            svg()
                                .path(asset(name))
                                .size(px(22.))
                                .text_color(rgb(crate::show::color(color, 0xffffff))),
                        )
                })))
                .child(Input::new(f))
                .child(button(cx, "add", "Insert SVG", Cmd::Symbol(Paste)));
        }
        let items = &self.show().data["slides"][&self.cue().id]["items"];
        for (i, item) in items
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, v)| v["type"] == "icon")
        {
            let title = if !string(&item["customSvg"]).is_empty() {
                "Custom SVG"
            } else {
                string(&item["id"])
            };
            let control = |label: &'static str, act: Change| {
                button(cx, "", label, Cmd::Symbol(act))
                    .px_1()
                    .flex_1()
                    .bg(theme::chrome(0x303543))
            };
            let fg =
                crate::show::color(css(string(&item["style"]), "color").unwrap_or(""), 0xffffff);
            body = body
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(format!("Icon {} · {title}", i + 1)),
                        )
                        .child(button(cx, "delete", "", Cmd::Symbol(Delete(i)))),
                )
                .child(
                    row().gap_1().children(
                        [
                            ("←", Move(i, -60, 0)),
                            ("↑", Move(i, 0, -60)),
                            ("↓", Move(i, 0, 60)),
                            ("→", Move(i, 60, 0)),
                            ("−", Size(i, -40)),
                            ("+", Size(i, 40)),
                        ]
                        .map(|(s, a)| control(s, a)),
                    ),
                )
                .child(
                    row().gap_1().children(
                        [
                            0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x63bbff, 0x4de6b3, 0x090918,
                        ]
                        .map(|c| {
                            button(cx, "", "", Cmd::Symbol(Color(i, c)))
                                .p_0()
                                .size(px(20.))
                                .bg(rgb(c))
                                .when(c == fg, |v| {
                                    v.border_2().border_color(theme::chrome(0xf0008c))
                                })
                        }),
                    ),
                );
        }
        body
    }
    pub fn toggle_symbols(&mut self, delta: i32, w: &mut Window, cx: &mut Context<Self>) {
        if delta == 0 && self.symbols.custom.is_some() {
            self.symbols.custom = None;
        } else {
            self.page_symbols(delta, w, cx)
        }
    }
}
