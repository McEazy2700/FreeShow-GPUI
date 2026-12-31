use super::{PALETTES, STYLES, Visual};
use crate::{Cmd, Desk, V, col, formatting::css_set, row, show::Layer, theme, ui::button};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, div, prelude::*, px, rgb};
use serde_json::json;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Change {
    Add,
    Delete(usize),
    Style(usize),
    Palette(usize),
    Padding(usize, i8),
    Color(usize, Option<u32>),
    Move(usize, i16, i16),
    Size(usize, i16),
    Full(usize),
    Band(usize),
}
pub(crate) fn apply(items: &mut Vec<V>, change: Change) -> Result<()> {
    use Change::*;
    let index = match change {
        Add => {
            ensure!(
                items.iter().filter(|v| v["type"] == "visualizer").count() < 12,
                "Use up to twelve visualizers per slide"
            );
            // Insert behind lyrics so an opaque ambient style can be selected safely.
            items.insert(
                0,
                json!({
                    "type":"visualizer","id":crate::show::id(),
                    "style":"left:0px;top:0px;width:1920px;height:1080px;",
                    "visualizer":{"type":"bars","palette":"ocean","padding":0,"color":""}
                }),
            );
            return Ok(());
        }
        Delete(i)
        | Style(i)
        | Palette(i)
        | Padding(i, _)
        | Color(i, _)
        | Move(i, _, _)
        | Size(i, _)
        | Full(i)
        | Band(i) => i,
    };
    let item = items
        .get_mut(index)
        .filter(|i| i["type"] == "visualizer" && i["locked"] != true)
        .context("Choose an unlocked visualizer")?;
    let visual = Visual::read(item);
    let [x, y, w, h] = Layer::read(index, item).bounds;
    let bounds = |v: &mut V, x: f32, y: f32, w: f32, h: f32| {
        let w = w.clamp(80., 1920.);
        let h = h.clamp(48., 1080.);
        for (key, value) in [
            ("left", x.clamp(0., 1920. - w)),
            ("top", y.clamp(0., 1080. - h)),
            ("width", w),
            ("height", h),
        ] {
            css_set(&mut v["style"], key, &format!("{value}px"));
        }
    };
    match change {
        Delete(_) => {
            items.remove(index);
        }
        Move(_, dx, dy) => bounds(item, x + dx as f32, y + dy as f32, w, h),
        Size(_, delta) => {
            let dw = delta as f32;
            let dh = dw * h / w.max(1.);
            bounds(item, x - dw / 2., y - dh / 2., w + dw, h + dh);
        }
        Full(_) => bounds(item, 0., 0., 1920., 1080.),
        Band(_) => bounds(item, 0., 780., 1920., 300.),
        _ => {
            let v = &mut item["visualizer"];
            if v.is_null() {
                *v = json!({});
            }
            ensure!(v.is_object(), "Invalid visualizer settings");
            match change {
                Style(_) => v["type"] = json!(STYLES[(visual.kind + 1) % STYLES.len()].0),
                Palette(_) => {
                    v["palette"] = json!(PALETTES[(visual.palette + 1) % PALETTES.len()].0)
                }
                Color(_, c) => {
                    v["color"] = json!(c.map_or_else(String::new, |c| format!("#{c:06x}")))
                }
                Padding(_, by) => {
                    v["padding"] =
                        json!((visual.padding.round() as i32 + i32::from(by)).clamp(0, 64))
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(())
}
impl Desk {
    pub(crate) fn visualizer_tools(&self, cx: &Context<Self>) -> Div {
        use Change::*;
        let mut body = col().gap_1().flex_none().child(button(
            cx,
            "add",
            "Add visualizer",
            Cmd::Visualizer(Add),
        ));
        let items = &self.show().data["slides"][&self.cue().id]["items"];
        let mut found = false;
        for (i, v) in items
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, v)| v["type"] == "visualizer")
        {
            found = true;
            let visual = Visual::read(v);
            let control = |label: &'static str, action| {
                button(cx, "", label, Cmd::Visualizer(action))
                    .px_1()
                    .flex_1()
                    .bg(theme::chrome(0x303543))
            };
            body = body
                .child(
                    row()
                        .justify_between()
                        .child(format!("Visualizer {}", i + 1))
                        .child(button(cx, "delete", "", Cmd::Visualizer(Delete(i)))),
                )
                .child(
                    row()
                        .gap_1()
                        .child(control(STYLES[visual.kind].1, Style(i)))
                        .when(visual.ambient(), |s| {
                            s.child(control(PALETTES[visual.palette].0, Palette(i)))
                        }),
                )
                .child(
                    row()
                        .gap_1()
                        .child(control("Full", Full(i)))
                        .child(control("Lower", Band(i)))
                        .child(control("−", Padding(i, -1)))
                        .child(format!("{:.0}", visual.padding))
                        .child(control("+", Padding(i, 1))),
                )
                .child(
                    row().gap_1().children(
                        [
                            ("←", Move(i, -60, 0)),
                            ("↑", Move(i, 0, -60)),
                            ("↓", Move(i, 0, 60)),
                            ("→", Move(i, 60, 0)),
                            ("−", Size(i, -96)),
                            ("+", Size(i, 96)),
                        ]
                        .map(|(label, action)| control(label, action)),
                    ),
                )
                .child(
                    row()
                        .gap_1()
                        .child(control("Auto", Color(i, None)))
                        .children(
                            [0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x63bbff, 0x4de6b3].map(|c| {
                                button(cx, "", "", Cmd::Visualizer(Color(i, Some(c))))
                                    .size(px(17.))
                                    .p_0()
                                    .bg(rgb(c))
                            }),
                        ),
                );
        }
        if found {
            body=body.child(div().text_xs().child("Click a style or palette to cycle. Set the gap next to Lower. Enable live levels in Microphone."))
                .child(button(cx,"","Microphone",Cmd::Page("Microphone")));
        }
        body
    }
}
