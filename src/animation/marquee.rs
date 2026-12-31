use crate::{Layer, transition::DIRECTIONS};
use gpui::{Div, TextAlign, WindowTextSystem, canvas, div, point, prelude::*, px};
use serde_json::Value;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marquee {
    pub direction: &'static str,
    pub seconds: f32,
    pub gap: f32,
}
impl Default for Marquee {
    fn default() -> Self {
        Self {
            direction: "none",
            seconds: 30.,
            gap: 100.,
        }
    }
}
impl Marquee {
    pub fn read(v: &Value) -> Option<Self> {
        let direction = DIRECTIONS.iter().copied().find(|&d| v["type"] == d)?;
        let number = |key: &str, fallback: f32| {
            v[key]
                .as_f64()
                .or_else(|| v[key].as_str()?.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .map_or(fallback, |n| n as f32)
        };
        Some(Self {
            direction,
            seconds: number("speed", 30.).clamp(1., 3600.),
            gap: number("gap", 100.).clamp(-100., 2000.),
        })
    }
    pub(super) fn positions(
        self,
        extent: f32,
        content: f32,
        elapsed: f64,
        scale: f32,
    ) -> impl Iterator<Item = f32> {
        // Keep negative gaps useful without permitting an imported item to
        // generate unbounded copies on the presentation thread.
        let period = (content + self.gap * scale).max(extent / 48.).max(1.);
        let count = (extent / period).ceil().clamp(1., 48.) as usize + 2;
        let phase = (elapsed * count as f64 / (self.seconds as f64 * 1.5)).rem_euclid(1.) as f32;
        let backwards = matches!(self.direction, "right_left" | "bottom_top");
        let start = if backwards {
            -phase * period
        } else {
            (phase - 1.) * period
        };
        let overlap = ((content - period).max(0.) / period).ceil().min(8.) as i32;
        (-overlap..count as i32)
            .map(move |i| start + i as f32 * period)
            .filter(move |&p| p + content > 0. && p < extent)
    }
    pub fn render(
        self,
        layer: &Layer,
        scale: f32,
        fonts: &WindowTextSystem,
        start: Instant,
    ) -> Option<Div> {
        let horizontal = matches!(self.direction, "left_right" | "right_left");
        let font = px((layer.size * scale).max(0.5));
        let lh = font * 1.16;
        let width = px(layer.bounds[2] * scale);
        let lines = fonts
            .shape_text(
                layer.text.clone().into(),
                font,
                layer.rich.animation_runs(),
                (!horizontal).then_some(width),
                None,
            )
            .ok()?;
        if lines.is_empty() {
            return None;
        }
        let content_width = lines
            .iter()
            .map(|l| f32::from(l.width()))
            .fold(0., f32::max);
        // The marquee may contain a complete credit roll. Paint only paragraphs
        // intersecting the clipping rectangle instead of submitting every glyph.
        let mut offsets = Vec::with_capacity(lines.len() + 1);
        let mut content_height = 0.;
        offsets.push(content_height);
        for line in &lines {
            content_height += f32::from(line.size(lh).height);
            offsets.push(content_height);
        }
        let align = match layer.align.as_str() {
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            _ => TextAlign::Center,
        };
        let vertical = match layer.vertical.as_str() {
            "start" | "flex-start" => 0.,
            "end" | "flex-end" => 1.,
            _ => 0.5,
        };
        let delay = layer
            .timing
            .as_ref()
            .map_or(0., |t| t.delays[0] as f64 / 1000.);
        Some(
            div().relative().size_full().overflow_hidden().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, win, cx| {
                        let elapsed = (start.elapsed().as_secs_f64() - delay).max(0.);
                        let [w, h] = [bounds.size.width, bounds.size.height].map(f32::from);
                        let (extent, content) = if horizontal {
                            (w, content_width)
                        } else {
                            (h, content_height)
                        };
                        for pos in self.positions(extent, content, elapsed, scale) {
                            let (x, y) = if horizontal {
                                (pos, (h - content_height) * vertical)
                            } else {
                                (0., pos)
                            };
                            let first = offsets.partition_point(|top| *top <= -y).saturating_sub(1);
                            let last = offsets.partition_point(|top| *top < h - y).min(lines.len());
                            if first >= last {
                                continue;
                            }
                            let align = if horizontal { TextAlign::Left } else { align };
                            for i in first..last {
                                let at = bounds.origin + point(px(x), px(y + offsets[i]));
                                let _ = lines[i].paint_background(at, lh, align, None, win, cx);
                                let _ = lines[i].paint(at, lh, align, None, win, cx);
                            }
                        }
                        win.request_animation_frame();
                    },
                )
                .absolute()
                .size_full(),
            ),
        )
    }
}
