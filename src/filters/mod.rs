//! FreeShow background colors are applied to the selected occurrence. Media
//! adjustments follow the inherited source, while layout filters do not.
mod color;
mod edit;
mod image;
#[cfg(test)]
mod tests;

use crate::{V, string};
use color::Tables;
pub(crate) use edit::{Change, adjust};
pub(crate) use image::{Video, still};
use std::{
    hash::{Hash, Hasher},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub(crate) enum Channel {
    Brightness,
    Contrast,
    Saturation,
    Hue,
    Invert,
    Grayscale,
    Sepia,
    Opacity,
}

impl Channel {
    const ALL: [Self; 8] = [
        Self::Brightness,
        Self::Contrast,
        Self::Saturation,
        Self::Hue,
        Self::Grayscale,
        Self::Sepia,
        Self::Invert,
        Self::Opacity,
    ];
    fn name(self) -> &'static str {
        use Channel::*;
        match self {
            Brightness => "brightness",
            Contrast => "contrast",
            Saturation => "saturate",
            Hue => "hue-rotate",
            Invert => "invert",
            Grayscale => "grayscale",
            Sepia => "sepia",
            Opacity => "opacity",
        }
    }
    fn base(self) -> f32 {
        use Channel::*;
        match self {
            Brightness | Contrast | Saturation | Opacity => 1.,
            _ => 0.,
        }
    }
    fn limit(self) -> f32 {
        match self {
            Self::Brightness | Self::Contrast | Self::Saturation => 10.,
            Self::Hue => 360.,
            _ => 1.,
        }
    }
    fn read(self, raw: &str) -> Option<f32> {
        let number = |s: &str| s.trim().parse::<f32>().ok().filter(|n| n.is_finite());
        if self == Self::Hue {
            let value = if let Some(d) = raw.strip_suffix("deg") {
                number(d)?
            } else if let Some(t) = raw.strip_suffix("turn") {
                number(t)? * 360.
            } else if let Some(g) = raw.strip_suffix("grad") {
                number(g)? * 0.9
            } else if let Some(r) = raw.strip_suffix("rad") {
                number(r)?.to_degrees()
            } else {
                number(raw)?
            };
            return value.is_finite().then(|| value.rem_euclid(360.));
        }
        let n = if let Some(p) = raw.strip_suffix('%') {
            number(p)? / 100.
        } else {
            number(raw)?
        };
        (n >= 0.).then(|| n.min(self.limit()))
    }
}

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
struct Op(Channel, i32);
impl Op {
    fn new(channel: Channel, value: f32) -> Self {
        Self(channel, (value * 10000.).round() as i32)
    }
    fn value(self) -> f32 {
        self.1 as f32 / 10000.
    }
}

const MAX_TEXT: usize = 2048;
const MAX_OPS: usize = 16;

// Never execute CSS, load URLs or evaluate expressions from a document.
// Only a short flat list of named, finite numeric operations is accepted.
fn operations(css: &str) -> Option<Vec<Op>> {
    parse(css, true)
}
fn parse(css: &str, editing: bool) -> Option<Vec<Op>> {
    let mut rest = css.trim();
    if rest.len() > MAX_TEXT {
        return None;
    }
    let mut ops = Vec::new();
    if rest == "none" {
        return Some(ops);
    }
    let mut count = 0;
    while !rest.is_empty() {
        count += 1;
        if count > MAX_OPS {
            return None;
        }
        let (name, tail) = rest.split_once('(')?;
        let (value, tail) = tail.split_once(')')?;
        if value.contains('(') {
            return None;
        }
        if let Some(ch) = Channel::ALL
            .into_iter()
            .find(|i| name.trim().eq_ignore_ascii_case(i.name()))
        {
            ops.push(Op::new(ch, ch.read(value.trim())?));
        } else if name.trim() != "blur" || editing && !matches!(value.trim(), "0px" | "0") {
            // Keep unsupported syntax in the original file, outside the
            // editable list. We must not silently replace it with a preset.
            return None;
        }
        rest = tail.trim_start();
    }
    Some(ops)
}

#[derive(Debug)]
pub(crate) struct Plan {
    ops: Vec<Op>,
    tables: OnceLock<Tables>,
}
impl PartialEq for Plan {
    fn eq(&self, other: &Self) -> bool {
        self.ops == other.ops
    }
}
impl Eq for Plan {}
impl Hash for Plan {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.ops.hash(h)
    }
}

impl Plan {
    fn tables(&self) -> &Tables {
        self.tables.get_or_init(|| Tables::compile(&self.ops))
    }
    fn apply(&self, pixels: &mut [u8]) {
        self.tables().apply(pixels)
    }
    pub(crate) fn media(media: &V) -> Option<Arc<Self>> {
        let css = media["filters"]
            .as_str()
            .unwrap_or_else(|| string(&media["filter"]));
        Self::combine(None, css)
    }
    pub(crate) fn combine(base: Option<&Arc<Self>>, css: &str) -> Option<Arc<Self>> {
        if css.is_empty() {
            return base.cloned();
        }
        let mut ops = parse(css, false).unwrap_or_default();
        ops.retain(|op| op.value() != op.0.base());
        if ops.is_empty() {
            return base.cloned();
        }
        if let Some(base) = base {
            let mut both = base.ops.clone();
            both.extend(ops);
            ops = both;
        }
        Some(Arc::new(Self {
            ops,
            tables: OnceLock::new(),
        }))
    }
}

pub(crate) fn solid(cue: &crate::Cue) -> u32 {
    let rgb = crate::color(&cue.bg, 0);
    if let Some(plan) = &cue.adjustment
        && cue.image.is_none()
        && cue.motion.is_none()
    {
        let mut pixel = [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8, 255];
        plan.apply(&mut pixel);
        let [b, g, r, a] = pixel.map(u32::from);
        ((r * a / 255) << 16) | ((g * a / 255) << 8) | (b * a / 255)
    } else {
        rgb
    }
}
