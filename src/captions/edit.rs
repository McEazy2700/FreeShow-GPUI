use super::Caption;
use crate::{Cmd, Desk, V, col, formatting::css_set, row, show::Layer, ui::button, widget::Widget};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, FontWeight, TextAlign, prelude::*};
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Change {
    Add,
    Remove(usize),
    Size(usize, i8),
    Time(usize, i8),
    Place(usize, i16),
    Align(usize),
    Bold(usize),
    Ink(usize, u32),
    Backdrop(usize),
}
pub(crate) fn apply(items: &mut Vec<V>, change: Change) -> Result<()> {
    use Change::*;
    let i = match change {
        Add => {
            ensure!(
                items.iter().filter(|v| v["type"] == "captions").count() < 8,
                "Use up to eight captions items"
            );
            let id = crate::show::id();
            items.push(json!({"id":id,"type":"captions","textFit":"none","style":"left:80px;top:760px;width:1760px;height:260px;",
                "captions":{"language":"en-US","roomId":format!("freeshow{}",&id[..6]),"showtime":5,"style":"font-size:64px;color:#ffffff;background-color:#000000cd;text-align:center;font-weight:bold;"}}));
            return Ok(());
        }
        Remove(i)
        | Size(i, _)
        | Time(i, _)
        | Place(i, _)
        | Align(i)
        | Bold(i)
        | Ink(i, _)
        | Backdrop(i) => i,
    };
    let item = items
        .get_mut(i)
        .filter(|v| v["type"] == "captions" && v["locked"] != true)
        .context("Choose an unlocked captions item")?;
    if matches!(change, Remove(_)) {
        items.remove(i);
        return Ok(());
    }
    if let Place(_, top) = change {
        let h = Layer::read(i, item).bounds[3].clamp(1., 1080.);
        css_set(
            &mut item["style"],
            "top",
            &format!("{}px", (top as f32).clamp(0., 1080. - h)),
        );
        return Ok(());
    }
    let style = Caption::read(item);
    let data = &mut item["captions"];
    if data.is_null() {
        *data = json!({});
    }
    ensure!(data.is_object(), "Invalid captions settings");
    if let Time(_, n) = change {
        data["showtime"] = json!((i32::from(style.seconds) + i32::from(n)).clamp(1, 60));
        return Ok(());
    }
    let css = &mut data["style"];
    ensure!(css.is_string() || css.is_null(), "Invalid captions style");
    match change {
        Size(_, n) => css_set(
            css,
            "font-size",
            &format!("{}px", (style.points + n as f32).clamp(12., 180.)),
        ),
        Align(_) => css_set(
            css,
            "text-align",
            match style.align {
                TextAlign::Left => "center",
                TextAlign::Center => "right",
                _ => "left",
            },
        ),
        Bold(_) => css_set(
            css,
            "font-weight",
            if style.run.font.weight == FontWeight::BOLD {
                "normal"
            } else {
                "bold"
            },
        ),
        Ink(_, c) => css_set(css, "color", &format!("#{c:06x}")),
        Backdrop(_) => css_set(
            css,
            "background-color",
            if style.run.background_color.is_some_and(|c| c.a > 0.) {
                "transparent"
            } else {
                "#000000cd"
            },
        ),
        _ => unreachable!(),
    }
    Ok(())
}
impl Desk {
    pub(crate) fn captions_preview(&self, cue: &mut crate::Cue) {
        for layer in Arc::make_mut(&mut cue.layers) {
            if let Some(Widget::Captions(item)) = layer.widget.as_deref() {
                let mut item = item.clone();
                item.demo = true;
                layer.widget = Some(Arc::new(Widget::Captions(item)));
            }
        }
    }
    pub(crate) fn captions_tools(&self, cx: &Context<Self>) -> Div {
        use Change::*;
        let mut p =
            col()
                .flex_none()
                .gap_1()
                .child(button(cx, "add", "Add captions", Cmd::Caption(Add)));
        for layer in self.cue().layers.iter() {
            let Some(Widget::Captions(item)) = layer.widget.as_deref() else {
                continue;
            };
            let i = layer.item;
            let btn = |s: &'static str, a| button(cx, "", s, Cmd::Caption(a)).flex_1().px_1();
            let line = || row().gap_1().flex_wrap();
            p = p
                .child(line().child(format!("Captions {}", i + 1)).child(button(
                    cx,
                    "delete",
                    "",
                    Cmd::Caption(Remove(i)),
                )))
                .child(
                    line()
                        .child(btn("Top", Place(i, 50)))
                        .child(btn("Middle", Place(i, 410)))
                        .child(btn("Lower", Place(i, 760))),
                )
                .child(
                    line()
                        .child(btn("A−", Size(i, -4)))
                        .child(format!("{:.0} px", item.points))
                        .child(btn("A+", Size(i, 4)))
                        .child(btn("Align", Align(i)))
                        .child(btn("Bold", Bold(i))),
                )
                .child(
                    line()
                        .child(btn("White", Ink(i, 0xffffff)))
                        .child(btn("Yellow", Ink(i, 0xffdf51)))
                        .child(btn("Box", Backdrop(i))),
                )
                .child(
                    line()
                        .child("Timeout")
                        .child(btn("−", Time(i, -1)))
                        .child(format!("{} s", item.seconds))
                        .child(btn("+", Time(i, 1))),
                );
        }
        p.child(button(cx, "text", "Caption feed", Cmd::Page("Captions")))
    }
}
