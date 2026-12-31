use super::{Plate, local};
use crate::{Cmd::CameraBox, Desk, V, col, formatting::css_set, id, json, row, string, ui::button};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, div, prelude::*, px};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Add,
    Place(usize, &'static str),
    Fit(usize, &'static str),
    Remove(usize),
}

fn place(item: &mut V, preset: &str) -> Result<()> {
    let rect = match preset {
        "Left" => [64, 64, 640, 360],
        "Right" => [1216, 64, 640, 360],
        "Lower left" => [64, 656, 640, 360],
        "Lower right" => [1216, 656, 640, 360],
        "Center" => [320, 90, 1280, 720],
        "Full" => [0, 0, 1920, 1080],
        _ => anyhow::bail!("Unknown camera position"),
    };
    for (k, n) in ["left", "top", "width", "height"].into_iter().zip(rect) {
        css_set(&mut item["style"], k, &format!("{n}px"));
    }
    Ok(())
}

pub(crate) fn write(items: &mut Vec<V>, op: Action) -> Result<()> {
    use Action::*;
    let i = match op {
        Add => {
            let mut v = json!({"id":id(),"type":"media","mediaType":"input",
                "device":{"type":"camera","name":"","group":"","id":""},"fit":"contain"});
            place(&mut v, "Right")?;
            items.push(v);
            return Ok(());
        }
        Place(i, _) | Fit(i, _) | Remove(i) => i,
    };
    let v = items.get_mut(i).context("Camera item has moved")?;
    ensure!(local(v), "Select a camera box");
    ensure!(
        v["locked"] != true && v["readOnly"] != true,
        "Camera item is locked"
    );
    match op {
        Place(_, preset) => place(v, preset)?,
        Fit(_, value) if matches!(value, "cover" | "contain" | "fill") => v["fit"] = json!(value),
        Remove(_) => {
            items.remove(i);
        }
        _ => anyhow::bail!("Invalid camera edit"),
    }
    Ok(())
}

impl Desk {
    pub(crate) fn camera_boxes(&self, cx: &Context<Self>) -> Div {
        use Action::*;
        let mut panel =
            col()
                .gap_1()
                .flex_none()
                .child(button(cx, "add", "Camera box", CameraBox(Add)));
        let items = &self.show().data["slides"][&self.cue().id]["items"];
        for l in self.cue().layers.iter().filter(|l| l.camera.is_some()) {
            let i = l.item;
            let [x, y, w, h] = l.bounds;
            let desc = format!("Camera • {w:.0} × {h:.0} at {x:.0}, {y:.0}");
            panel = panel.child(div().text_size(px(12.)).child(desc));
            if matches!(l.camera.as_deref(), Some(Plate::Unavailable)) {
                panel = panel.child("Unsupported crop or effect. Camera hidden.");
            }
            if items[i]["locked"] == true || items[i]["readOnly"] == true {
                panel = panel.child("Locked");
                continue;
            }
            let fit = string(&items[i]["fit"]);
            panel = panel
                .child(
                    row().flex_wrap().children(
                        [
                            "Left",
                            "Right",
                            "Lower left",
                            "Lower right",
                            "Center",
                            "Full",
                        ]
                        .map(|label| button(cx, "", label, CameraBox(Place(i, label))).px_1()),
                    ),
                )
                .child(
                    row()
                        .flex_wrap()
                        .children(
                            [("Contain", "contain"), ("Cover", "cover"), ("Fill", "fill")].map(
                                |(label, mode)| {
                                    button(cx, "", label, CameraBox(Fit(i, mode))).px_1().when(
                                        fit == mode || fit.is_empty() && mode == "contain",
                                        |b| b.bg(crate::theme::chrome(0x191923)),
                                    )
                                },
                            ),
                        )
                        .child(button(cx, "delete", "", CameraBox(Remove(i)))),
                )
                .child(div().text_size(px(11.)).child(
                    "Present this slide. In Camera, start a preview and choose Take to boxes.",
                ));
        }
        panel
    }
}
