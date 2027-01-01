//! FreeShow media items retain their original files, box and fractional
//! percentage edges. "clip" trims the visible box. "ppt" keeps the box
//! and expands the original image behind it. Neither operation edits pixels.
use crate::{Cmd, Cue, Desk, Layer, Show, V, col, ext, id, json, local_file, row, ui::button};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, div, img, prelude::*, px, relative};
use std::{path::PathBuf, sync::Arc};

const EDGES: [&str; 4] = ["left", "top", "right", "bottom"];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Edges {
    clip: bool,
    offsets: [f32; 4],
}

impl Edges {
    fn read(value: &V) -> Option<Self> {
        if !value.is_null() && !value.is_object() {
            return None;
        }
        let mut offsets = [0.; 4];
        for (out, name) in offsets.iter_mut().zip(EDGES) {
            let edge = &value[name];
            if !edge.is_null() {
                let v = edge
                    .as_f64()
                    .or_else(|| edge.as_str()?.trim().parse().ok())?;
                if !(0. ..=99.).contains(&v) {
                    return None;
                }
                *out = v as f32;
            }
        }
        if offsets[0] + offsets[2] > 99.00001 || offsets[1] + offsets[3] > 99.00001 {
            return None;
        }
        let clip = match &value["type"] {
            V::Null => offsets == [0.; 4],
            t if t == "clip" => true,
            t if t == "ppt" || t == "" => false,
            _ => return None,
        };
        Some(Self { clip, offsets })
    }

    fn geometry(self) -> Geometry {
        let [l, t, r, b] = self.offsets.map(|x| x / 100.);
        let w = 1. - l - r;
        let h = 1. - t - b;
        Geometry {
            outer: if self.clip {
                [l, t, w, h]
            } else {
                [0., 0., 1., 1.]
            },
            inner: [-l / w, -t / h, 1. / w, 1. / h],
        }
    }
}

#[derive(Debug)]
struct Geometry {
    outer: [f32; 4],
    inner: [f32; 4],
}

// None on a Layer is the common, no-crop fast path. A malformed crop must
// never accidentally reveal parts of a photo the operator chose to conceal.
#[derive(Debug)]
pub(crate) struct Crop(Option<Geometry>);

fn relative_to(bounds: [f32; 4], relative: [f32; 4]) -> [f32; 4] {
    let [x, y, w, h] = bounds;
    let [left, top, width, height] = relative;
    [x + left * w, y + top * h, width * w, height * h]
}

impl Crop {
    pub(crate) fn read(item: &V) -> Option<Arc<Self>> {
        if item["cropping"].is_null()
            || !item["src"].as_str().is_some_and(|p| croppable(p.as_ref()))
            || crate::camera_item::input(item)
        {
            return None;
        }
        let edges = Edges::read(&item["cropping"]);
        if edges.is_some_and(|e| e.offsets == [0.; 4]) {
            return None;
        }
        Some(Arc::new(Self(edges.map(Edges::geometry))))
    }

    pub(crate) fn bounds(&self, original: [f32; 4]) -> Option<[f32; 4]> {
        Some(relative_to(original, self.0.as_ref()?.outer))
    }

    pub(crate) fn inner(&self) -> Option<[f32; 4]> {
        Some(self.0.as_ref()?.inner)
    }
}

pub(crate) fn draw(holder: Div, layer: &Layer, path: &std::path::Path) -> Div {
    let source = crate::filters::still(path.to_owned().into(), layer.adjustment.as_ref());
    let image = img(source).object_fit(layer.fit.mode());
    if let Some(crop) = &layer.crop {
        let Some([x, y, w, h]) = crop.inner() else {
            return holder;
        };
        holder.child(
            image
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w))
                .h(relative(h)),
        )
    } else {
        holder.child(image.size_full())
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Add(PathBuf),
    Step(usize, usize, i8),
    Clip(usize, bool),
    LoopVideo(usize, bool),
    Fit(usize, &'static str),
    Reset(usize),
    Remove(usize),
}

fn croppable(path: &std::path::Path) -> bool {
    if crate::video::video(path) {
        return crate::video_item::eligible(path);
    }
    local_file(path) && matches!(ext(path).as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp")
}

pub(crate) fn edit(show: &mut Show, cue: &Cue, action: Action) -> Result<()> {
    use Action::*;
    let layout = &show.data["layouts"][show.layout()];
    let entry = &layout["slides"][cue.index];
    let parent = &show.data["slides"][crate::string(&entry["id"])];
    ensure!(
        show.data["locked"] != true
            && layout["locked"] != true
            && entry["locked"] != true
            && parent["locked"] != true
            && show.options(cue)["locked"] != true
            && show.data["slides"][&cue.id]["locked"] != true,
        "This slide, group or layout is locked"
    );
    let items = &mut show.data["slides"][&cue.id]["items"];
    let index = match action {
        Add(path) => {
            ensure!(
                croppable(&path) && path.to_str().is_some(),
                "Choose a local image or video"
            );
            if items.is_null() {
                *items = json!([]);
            }
            items
                .as_array_mut()
                .context("Invalid slide items")?
                .push(json!({
                    "id":id(),"type":"media","mediaType":if crate::video::video(&path) {"file"} else {"image"},"src":path,"fit":"contain",
                    "style":"left:480px;top:270px;width:960px;height:540px;"
                }));
            return Ok(());
        }
        Step(i, ..) | Clip(i, _) | LoopVideo(i, _) | Fit(i, _) | Reset(i) | Remove(i) => i,
    };
    let item = items
        .get_mut(index)
        .context("Media item no longer exists")?;
    ensure!(
        !crate::camera_item::input(item)
            && item["src"]
                .as_str()
                .is_some_and(|path| croppable(path.as_ref())),
        "Choose an image or video item"
    );
    ensure!(
        item["locked"] != true && item["readOnly"] != true,
        "This media item is locked"
    );
    if let LoopVideo(_, repeat) = action {
        ensure!(
            crate::video_item::Source::read(item).is_some(),
            "Choose a video item"
        );
        item["loop"] = json!(repeat);
        return Ok(());
    }
    if let Remove(_) = action {
        ensure!(
            item["lines"].is_null()
                && matches!(crate::string(&item["type"]), "media" | "image" | ""),
            "This is a composite item"
        );
        // Only detach this item. The original file, other copies and any
        // background referencing the same path remain untouched.
        items
            .as_array_mut()
            .context("Invalid slide items")?
            .remove(index);
        return Ok(());
    }
    if let Fit(_, mode) = action {
        ensure!(
            matches!(mode, "contain" | "cover" | "fill"),
            "Unknown media fit"
        );
        item["fit"] = json!(mode);
        return Ok(());
    }
    let crop = &mut item["cropping"];
    if let Reset(_) = action {
        // Preserve extension metadata saved by newer versions.
        if let Some(fields) = crop.as_object_mut() {
            for field in EDGES.into_iter().chain(["type"]) {
                fields.remove(field);
            }
            if !fields.is_empty() {
                return Ok(());
            }
        }
        item.as_object_mut()
            .context("Invalid media item")?
            .remove("cropping");
        return Ok(());
    }
    let edges = Edges::read(crop).context("Unrecognized crop. Reset it first.")?;
    match action {
        Step(_, edge, delta) => {
            let field = EDGES.get(edge).context("Unknown crop edge")?;
            let max = (99. - edges.offsets[edge ^ 2]).max(0.);
            let next = (edges.offsets[edge] + delta as f32).clamp(0., max);
            crop[*field] = json!(next);
            crop["type"] = json!(if edges.clip { "clip" } else { "ppt" });
        }
        Clip(_, clip) => crop["type"] = json!(if clip { "clip" } else { "ppt" }),
        _ => unreachable!(),
    }
    Ok(())
}

impl Desk {
    pub(crate) fn image_crops(&self, cx: &Context<Self>) -> Div {
        use Action::*;
        let mut panel = col().gap_1().flex_none();
        let selected = self.editor.position.single();
        let images = self.cue().layers.iter().filter(|l| {
            (l.image.is_some() || l.video.is_some()) && selected.is_none_or(|i| i == l.item)
        });
        // Avoid creating a full control panel per photo on large collages.
        if selected.is_none() && images.clone().nth(2).is_some() {
            return panel.child("Select an image or video to crop it.");
        }
        let action = |label: &'static str, op| button(cx, "", label, Cmd::Crop(op)).px_1();
        let mode =
            |label, op, on| action(label, op).when(on, |b| b.bg(crate::theme::chrome(0x191923)));
        for layer in images {
            let i = layer.item;
            let item = &self.show().data["slides"][&self.cue().id]["items"][i];
            let title = div().flex_1().child(format!(
                "{} {} • Crop",
                if layer.video.is_some() {
                    "Video"
                } else {
                    "Image"
                },
                i + 1
            ));
            if item["locked"] == true || item["readOnly"] == true {
                panel = panel.child(row().child(title).child("Locked"));
                continue;
            }
            panel = panel.child(row().child(title).child(action("Reset", Reset(i))).when(
                item["lines"].is_null()
                    && matches!(crate::string(&item["type"]), "media" | "image" | ""),
                |d| d.child(button(cx, "delete", "", Cmd::Crop(Remove(i)))),
            ));
            if layer.video.is_some() {
                panel = panel.child(
                    row()
                        .gap_1()
                        .child(mode("Loop", LoopVideo(i, true), item["loop"] != false))
                        .child(mode(
                            "Play once",
                            LoopVideo(i, false),
                            item["loop"] == false,
                        )),
                );
            }
            let Some(edges) = Edges::read(&item["cropping"]) else {
                panel = panel.child("Invalid crop. Reset it to show this item.");
                continue;
            };
            panel = panel.child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .child(mode("Clip", Clip(i, true), edges.clip))
                    .child(mode("Zoom", Clip(i, false), !edges.clip)),
            );
            for (j, label) in ["Left", "Top", "Right", "Bottom"].into_iter().enumerate() {
                let value = edges.offsets[j];
                let amount = if value.fract() == 0. {
                    format!("{value:.0}")
                } else {
                    format!("{value:.1}")
                };
                panel = panel.child(
                    row()
                        .text_size(px(12.))
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(82.))
                                .child(format!("{label} {amount}%")),
                        )
                        .children(
                            [("−5", -5), ("−1", -1), ("+1", 1), ("+5", 5)]
                                .map(|(s, n)| action(s, Step(i, j, n))),
                        ),
                );
            }
            let fit = crate::string(&item["fit"]);
            panel = panel.child(row().flex_wrap().children(
                [("Contain", "contain"), ("Cover", "cover"), ("Fill", "fill")].map(|(name, v)| {
                    mode(
                        name,
                        Fit(i, v),
                        fit == v || (fit.is_empty() && v == "contain"),
                    )
                }),
            ));
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, Crop, EDGES, edit, relative_to};
    use crate::{Show, json};

    #[test]
    fn clip_and_zoom_match_the_original_percent_geometry() {
        let box_rect = [0., 0., 960., 540.];
        let fields = |kind| json!({"src":"test.png","cropping":{"type":kind,"left":"25","right":25,"bottom":50}});
        let clip = Crop::read(&fields("clip")).unwrap();
        assert_eq!(clip.bounds(box_rect), Some([240., 0., 480., 270.]));
        assert_eq!(
            relative_to(clip.bounds(box_rect).unwrap(), clip.inner().unwrap()),
            box_rect
        );
        let zoom = Crop::read(&fields("ppt")).unwrap();
        assert_eq!(zoom.bounds(box_rect), Some(box_rect));
        assert_eq!(
            relative_to(box_rect, zoom.inner().unwrap()),
            [-480., 0., 1920., 1080.]
        );
        let legacy = Crop::read(&json!({"src":"test.png","cropping":{"left":20}})).unwrap();
        assert_eq!(legacy.bounds(box_rect), Some(box_rect));
        assert!(Crop::read(&json!({"src":"test.png","cropping":{"type":"clip"}})).is_none());
        assert!(
            Crop::read(&json!({"type":"camera","src":"cam.png","cropping":{"top":10}})).is_none()
        );
    }

    #[test]
    fn edits_roundtrip_without_opening_the_source_or_mutating_held_cues() {
        let mut show = Show::new("Image", &[("One", "Title")]);
        let cue = show.cues[0].clone();
        edit(&mut show, &cue, Add("Local photo.jpg".into())).unwrap();
        show.compile().unwrap();
        let held = show.cues[0].clone();
        let item = &mut show.data["slides"][&cue.id]["items"][1];
        item["cropping"] = json!({"clipMetadata":"keep","type":"clip","left":12.5});
        let original = item["style"].clone();
        for (edge, delta) in [(0, 5), (1, 5), (2, 99), (3, 99)] {
            edit(&mut show, &cue, Step(1, edge, delta)).unwrap();
        }
        edit(&mut show, &cue, Clip(1, false)).unwrap();
        edit(&mut show, &cue, Fit(1, "cover")).unwrap();
        let mut show = Show::parse(&String::from_utf8(show.export().unwrap()).unwrap()).unwrap();
        let updated = &show.data["slides"][&cue.id]["items"][1];
        assert_eq!(updated["style"], original);
        assert_eq!(updated["src"], "Local photo.jpg");
        assert_eq!(updated["fit"], "cover");
        assert_eq!(updated["cropping"]["type"], "ppt");
        for (edge, value) in EDGES.into_iter().zip([17.5, 5., 81.5, 94.]) {
            assert_eq!(updated["cropping"][edge].as_f64(), Some(value));
        }
        assert!(held.layers[1].crop.is_none());
        assert!(show.cues[0].layers[1].crop.is_some());
        edit(&mut show, &cue, Reset(1)).unwrap();
        assert_eq!(
            show.data["slides"][&cue.id]["items"][1]["cropping"],
            json!({"clipMetadata":"keep"})
        );
    }

    #[test]
    fn removing_one_image_does_not_delete_the_source_a_duplicate_or_held_cue() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("a.jpg");
        std::fs::write(&path, b"fixture").unwrap();
        let mut show = Show::new("Crop", &[("Intro", "Keep this title")]);
        let cue = show.cues[0].clone();
        edit(&mut show, &cue, Add(path.clone())).unwrap();
        edit(&mut show, &cue, Add(path.clone())).unwrap();
        edit(&mut show, &cue, Step(2, 0, 25)).unwrap();
        show.compile().unwrap();
        let before = show.clone();
        let held = show.cues[0].clone();
        assert!(edit(&mut show, &held, Remove(0)).is_err());
        edit(&mut show, &held, Remove(1)).unwrap();
        show.compile().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"fixture");
        assert_eq!(show.cues[0].layers.len(), 2);
        assert_eq!(show.cues[0].layers[0].text, "Keep this title");
        assert!(show.cues[0].layers[1].crop.is_some());
        assert_eq!(held.layers.len(), 3);
        assert_eq!(
            before.data["slides"][&held.id]["items"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn invalid_crop_never_reveals_the_full_image_and_locked_edits_are_atomic() {
        let mut show = Show::new("Crop", &[]);
        let cue = show.cues[0].clone();
        assert!(edit(&mut show, &cue, Add("//network/image.png".into())).is_err());
        assert!(edit(&mut show, &cue, Add("movie.mp4".into())).is_err());
        edit(&mut show, &cue, Add("photo.png".into())).unwrap();
        for bad in [
            json!("oops"),
            json!({"top":-4}),
            json!({"type":"unknown"}),
            json!({"left":45,"right":55}),
            json!({"bottom":"NaN"}),
        ] {
            let item = &mut show.data["slides"][&cue.id]["items"][1];
            item["cropping"] = bad;
            let crop = Crop::read(item).unwrap();
            assert!(crop.bounds([0., 0., 240., 160.]).is_none());
            assert!(crop.inner().is_none());
            assert!(edit(&mut show, &cue, Step(1, 1, 1)).is_err());
            edit(&mut show, &cue, Reset(1)).unwrap();
        }
        show.data["slides"][&cue.id]["items"][1]["locked"] = json!(true);
        let before = show.data.clone();
        for op in [
            Step(1, 0, 1),
            Remove(1),
            Reset(1),
            Fit(1, "fill"),
            Clip(1, false),
            Step(0, 1, 1),
        ] {
            assert!(edit(&mut show, &cue, op).is_err());
        }
        assert_eq!(show.data, before);
    }
}
