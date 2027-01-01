//! Read a bounded set of visual properties once per source item. Draw the
//! panel as GPUI primitives, scaling design coordinates with the slide.
use crate::show::{css, string};
use gpui::{BoxShadow, Div, ObjectFit, Rgba, Styled, point, px, rgba};
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Panel {
    pub(crate) fill: Option<Rgba>,
    pub(crate) stroke: Option<(f32, Rgba)>,
    pub(crate) corners: [f32; 4],
    pub(crate) art: Option<Arc<crate::shapes::Art>>,
    pub(crate) inset: bool,
    pub(crate) opacity: f32,
    pub(crate) shadow: Option<([f32; 4], Rgba)>,
    pub padding: [f32; 4],
}
fn amount(s: &str) -> Option<f32> {
    let v = s.trim().trim_end_matches("px").parse::<f32>().ok()?;
    v.is_finite().then_some(v.clamp(-2000., 2000.))
}
fn ratio(s: &str) -> Option<f32> {
    Some(
        if let Some(percent) = s.strip_suffix('%') {
            amount(percent)? / 100.
        } else {
            amount(s)?
        }
        .clamp(0., 1.),
    )
}
pub fn paint(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16).ok()?;
        return Some(rgba(match hex.len() {
            8 => v,
            6 => (v << 8) | 255,
            3 | 4 => {
                let value = if hex.len() == 3 { (v << 4) | 15 } else { v };
                u32::from_be_bytes([12, 8, 4, 0].map(|shift| (((value >> shift) & 15) as u8) * 17))
            }
            _ => return None,
        }));
    }
    if let Some(body) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let mut channels = body.split([',', ' ', '/']).filter(|s| !s.is_empty());
        let mut channel = || {
            let c = channels.next()?;
            if c.ends_with('%') {
                ratio(c)
            } else {
                Some(amount(c)?.clamp(0., 255.) / 255.)
            }
        };
        let (r, g, b) = (channel()?, channel()?, channel()?);
        let a = match channels.next() {
            Some(v) => ratio(v)?,
            None => 1.,
        };
        return channels.next().is_none().then_some(Rgba { r, g, b, a });
    }
    Some(rgba(match s {
        "transparent" => 0,
        "white" => 0xffffffff,
        "black" => 0x000000ff,
        "red" => 0xff0000ff,
        "blue" => 0x0000ffff,
        "green" => 0x008000ff,
        "yellow" => 0xffff00ff,
        _ => return None,
    }))
}
fn dimensions_and_color(v: &str) -> (Vec<f32>, Option<Rgba>) {
    let mut dims = vec![];
    let mut color = None;
    let (start, end) = if let Some(begin) = v.find("rgb")
        && let Some(close) = v[begin..].find(')')
    {
        let end = begin + close + 1;
        color = paint(&v[begin..end]);
        (&v[..begin], &v[end..])
    } else {
        (v, "")
    };
    for piece in start
        .split_whitespace()
        .chain(end.split_whitespace())
        .take(12)
    {
        if let Some(n) = amount(piece) {
            dims.push(n);
        } else if color.is_none() {
            color = paint(piece);
        }
    }
    (dims, color)
}
impl Panel {
    pub fn read(style: &str, bounds: [f32; 4]) -> Option<Arc<Self>> {
        if ![
            "background",
            "border",
            "opacity",
            "shadow",
            "padding",
            "visibility",
            "display",
            "clip-path",
        ]
        .iter()
        .any(|k| style.contains(k))
        {
            return None;
        }
        let fill = css(style, "background-color")
            .or_else(|| css(style, "background"))
            .and_then(paint);
        let border = css(style, "border").unwrap_or_default();
        let (widths, ink) = dimensions_and_color(border);
        let w = css(style, "border-width")
            .and_then(amount)
            .or(widths.first().copied())
            .unwrap_or_default()
            .clamp(0., 200.);
        let stroke = (w > 0.
            && !border
                .split_whitespace()
                .any(|k| matches!(k, "none" | "hidden"))
            && !matches!(css(style, "border-style"), Some("none" | "hidden")))
        .then(|| {
            (
                w,
                css(style, "border-color")
                    .and_then(paint)
                    .or(ink)
                    .unwrap_or(rgba(0xffffffff)),
            )
        });
        let min = bounds[2].min(bounds[3]);
        let radius = |v: &str| {
            let r = if v.ends_with('%') {
                ratio(v)? * min
            } else {
                amount(v)?
            };
            Some(r.clamp(0., min * 0.5))
        };
        let values = css(style, "border-radius")
            .unwrap_or_default()
            .split('/')
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .take(4)
            .filter_map(radius)
            .collect::<Vec<_>>();
        let mut corners = match values.as_slice() {
            [a] => [*a; 4],
            [a, b] => [*a, *b, *a, *b],
            [a, b, c] => [*a, *b, *c, *b],
            [a, b, c, d] => [*a, *b, *c, *d],
            _ => [0.; 4],
        };
        for (i, key) in [
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ]
        .iter()
        .enumerate()
        {
            if let Some(r) = css(style, key).and_then(radius) {
                corners[i] = r;
            }
        }
        let art = crate::shapes::Art::read(style, bounds, corners, fill, stroke);
        let inset =
            css(style, "box-shadow").is_some_and(|s| s.split_whitespace().any(|v| v == "inset"));
        let opacity = if css(style, "visibility") == Some("hidden")
            || css(style, "display") == Some("none")
        {
            0.
        } else {
            css(style, "opacity").and_then(ratio).unwrap_or(1.)
        };
        let shadow = css(style, "box-shadow").and_then(|v| {
            let (dims, ink) = dimensions_and_color(v);
            let [x, y, rest @ ..] = dims.as_slice() else {
                return None;
            };
            Some((
                [
                    *x,
                    *y,
                    rest.first().copied().unwrap_or(0.).clamp(0., 300.),
                    rest.get(1).copied().unwrap_or(0.).clamp(-100., 100.),
                ],
                ink.unwrap_or(rgba(0x00000099)),
            ))
        });
        let mut padding = [0.; 4];
        if let Some(v) = css(style, "padding") {
            let dims = v
                .split_whitespace()
                .take(4)
                .filter_map(amount)
                .collect::<Vec<_>>();
            padding = match dims.as_slice() {
                [a] => [*a; 4],
                [a, b] => [*a, *b, *a, *b],
                [a, b, c] => [*a, *b, *c, *b],
                [a, b, c, d] => [*a, *b, *c, *d],
                _ => padding,
            };
        }
        for (i, key) in [
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ]
        .iter()
        .enumerate()
        {
            padding[i] = css(style, key)
                .and_then(amount)
                .unwrap_or(padding[i])
                .clamp(0., bounds[3 - i % 2] * 0.48);
        }
        Some(Arc::new(Self {
            fill,
            stroke,
            corners,
            art,
            inset,
            opacity,
            shadow,
            padding,
        }))
    }
    pub(crate) fn behind(&self, view: Div, rect: [f32; 4], scale: f32, opacity: f32) -> Div {
        if !self.inset
            && let Some(art) = &self.art
            && art.shaped()
            && let Some(shadow) = self.shadow
        {
            return art.shadow(view, rect, scale, shadow, self.opacity * opacity);
        }
        view
    }
    pub fn draw(&self, mut panel: Div, scale: f32) -> Div {
        if let Some(art) = &self.art {
            panel = art.draw(panel, scale);
        } else {
            if let Some(c) = self.fill {
                panel = panel.bg(c);
            }
            if let Some((width, c)) = self.stroke {
                panel = panel.border(px(width * scale)).border_color(c);
            }
        }
        let [tl, tr, br, bl] = self.corners.map(|v| px(v * scale));
        panel = panel
            .rounded_tl(tl)
            .rounded_tr(tr)
            .rounded_br(br)
            .rounded_bl(bl);
        if let Some(([x, y, blur, spread], c)) = self.shadow
            && !self.inset
            && !self.art.as_ref().is_some_and(|a| a.shaped())
        {
            panel = panel.shadow(vec![BoxShadow {
                color: c.into(),
                offset: point(px(x * scale), px(y * scale)),
                blur_radius: px(blur * scale),
                spread_radius: px(spread * scale),
            }]);
        }
        if let Some(shadow) = self.shadow
            && self.inset
        {
            panel = crate::shapes::inset(panel, scale, self.corners, shadow, self.art.clone());
        }
        let [t, r, b, l] = self.padding.map(|v| px(v * scale));
        panel.opacity(self.opacity).pt(t).pr(r).pb(b).pl(l)
    }
}
#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum Fit {
    Cover,
    Fill,
    Down,
    None,
    Contain,
}
impl Fit {
    pub fn read(v: &Value) -> Self {
        match string(&v["fit"]) {
            "cover" => Self::Cover,
            "fill" | "stretch" => Self::Fill,
            "scale-down" => Self::Down,
            "none" => Self::None,
            _ => Self::Contain,
        }
    }
    pub fn mode(self) -> ObjectFit {
        match self {
            Self::Cover => ObjectFit::Cover,
            Self::Fill => ObjectFit::Fill,
            Self::Down => ObjectFit::ScaleDown,
            Self::None => ObjectFit::None,
            Self::Contain => ObjectFit::Contain,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colors_padding_shadow_and_bounds() {
        assert_eq!(paint("#3af8"), paint("#33aaff88"));
        assert_eq!(paint("rgb(255 0 0 / 50%)").unwrap().a, 0.5);
        assert!(paint("rgba(NaN,1,1,1)").is_none());
        let p=Panel::read("background-color:rgba(10, 20, 30, .8);padding:5px 12px 7px;box-shadow:3px -2px 4px rgba(0, 0, 0, 0.7);border:6px solid #fff;border-radius:50%;",[0.,0.,500.,200.]).unwrap();
        assert_eq!(p.padding, [5., 12., 7., 12.]);
        assert_eq!(p.corners, [100.; 4]);
        assert_eq!(p.shadow.unwrap().0, [3., -2., 4., 0.]);
        assert_eq!(p.stroke.unwrap().0, 6.);
        assert_eq!(p.fill.unwrap().a, 0.8);
    }
}
