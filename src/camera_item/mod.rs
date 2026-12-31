//! FreeShow camera boxes are destinations. A show file never chooses a device.
//! Only an explicit operator take publishes a fresh frame to the current slide.
mod edit;
#[cfg(test)]
mod tests;

use crate::{Screen, V, string};
pub(crate) use edit::{Action, write};
use gpui::{Div, ObjectFit, RenderImage, div, img, prelude::*, relative};
use std::sync::Arc;

pub(crate) fn input(v: &V) -> bool {
    v["type"] == "camera" || (v["type"] == "media" && v["mediaType"] == "input")
}

fn local(v: &V) -> bool {
    input(v)
        && (v["device"]["type"] == "camera"
            || (v["type"] == "camera" && v["device"]["type"].is_null()))
}

#[derive(Debug, PartialEq)]
pub(crate) enum Plate {
    Full,
    Crop { rect: [f32; 4], clip: bool },
    Unavailable,
}

fn percentage(v: &V) -> Option<f32> {
    if v.is_null() {
        return Some(0.);
    }
    let n = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())?;
    (0. ..=99.).contains(&n).then_some(n as f32 / 100.)
}

impl Plate {
    pub(crate) fn read(v: &V) -> Option<Arc<Self>> {
        local(v).then(|| Arc::new(Self::geometry(v).unwrap_or(Self::Unavailable)))
    }

    fn geometry(v: &V) -> Option<Self> {
        // Do not silently show uncropped or unfiltered pixels.
        if v["flipped"] == true
            || v["flippedY"] == true
            || !matches!(string(&v["filter"]).trim(), "" | "none")
            || !matches!(string(&v["blend"]).trim(), "" | "normal")
        {
            return None;
        }
        let crop = &v["cropping"];
        if crop.is_null() {
            return Some(Self::Full);
        }
        if !crop.is_object() || !matches!(string(&crop["type"]), "" | "clip" | "ppt") {
            return None;
        }
        let x = percentage(&crop["left"])?;
        let y = percentage(&crop["top"])?;
        let w = 1. - x - percentage(&crop["right"])?;
        let h = 1. - y - percentage(&crop["bottom"])?;
        if w < 0.00999 || h < 0.00999 {
            return None;
        }
        if w == 1. && h == 1. {
            return Some(Self::Full);
        }
        Some(Self::Crop {
            rect: [x, y, w, h],
            clip: crop["type"] == "clip",
        })
    }

    pub(crate) fn draw(
        &self,
        holder: Div,
        fit: ObjectFit,
        frame: Option<&Arc<RenderImage>>,
    ) -> Div {
        let Some(frame) = frame else { return holder };
        match self {
            Self::Unavailable => holder,
            Self::Full => holder.child(img(frame.clone()).size_full().object_fit(fit)),
            Self::Crop {
                rect: [x, y, w, h],
                clip,
            } => {
                let area = div().absolute().overflow_hidden();
                let area = if *clip {
                    area.left(relative(*x))
                        .top(relative(*y))
                        .w(relative(*w))
                        .h(relative(*h))
                } else {
                    area.inset_0()
                };
                let mode = match fit {
                    ObjectFit::Cover => ObjectFit::Cover,
                    _ => ObjectFit::Fill,
                };
                holder.child(
                    area.child(
                        img(frame.clone())
                            .absolute()
                            .left(relative(-x / w))
                            .top(relative(-y / h))
                            .w(relative(1. / w))
                            .h(relative(1. / h))
                            .object_fit(mode),
                    ),
                )
            }
        }
    }
}

impl Screen {
    pub(crate) fn camera_count(&self) -> usize {
        self.current.as_ref().map_or(0, |cue| {
            cue.layers
                .iter()
                .filter(|l| matches!(l.camera.as_deref(), Some(Plate::Full | Plate::Crop { .. })))
                .count()
        })
    }

    // The decoder and a taken live source have exclusive use of the program
    // video slot. Keep texture retirement in sync with both routing modes.
    pub(crate) fn program_frame(&self) -> &Option<Arc<RenderImage>> {
        if self.camera_item.is_some() {
            &self.camera_item
        } else {
            &self.motion
        }
    }
}
