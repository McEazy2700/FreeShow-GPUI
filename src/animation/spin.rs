//! GPUI has no arbitrary text transform on Div. Shape with Cosmic Text once,
//! extract vector glyph paths and rotate them about the text box center.
//! A normal GPUI fade remains available for bitmap fonts and while warming up.
use crate::Layer;
use cosmic_text::ttf_parser::{GlyphId, OutlineBuilder};
use cosmic_text::{Align, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight};
use gpui::{
    Div, FontStyle, Hsla, PathBuilder, Pixels, Point, TextRun, WindowTextSystem, canvas, div,
    point, prelude::*, px,
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex, Once, OnceLock},
};

static FONTS: OnceLock<Mutex<FontSystem>> = OnceLock::new();
static START: Once = Once::new();

pub(super) fn warm() {
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("animation-fonts".into())
            .spawn(|| {
                let _ = FONTS.set(Mutex::new(FontSystem::new()));
            });
    });
}

#[derive(Clone, Copy)]
enum Segment {
    Move(Point<Pixels>),
    Line(Point<Pixels>),
    Quad(Point<Pixels>, Point<Pixels>),
    Cubic(Point<Pixels>, Point<Pixels>, Point<Pixels>),
    Close,
}
struct Trace {
    pos: [f32; 2],
    unit: f32,
    commands: Vec<Segment>,
}
impl Trace {
    fn p(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            px(self.pos[0] + self.unit * x),
            px(self.pos[1] - self.unit * y),
        )
    }
}
impl OutlineBuilder for Trace {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Segment::Move(self.p(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Segment::Line(self.p(x, y)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.commands
            .push(Segment::Quad(self.p(x, y), self.p(x1, y1)));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.commands
            .push(Segment::Cubic(self.p(x, y), self.p(x1, y1), self.p(x2, y2)));
    }
    fn close(&mut self) {
        self.commands.push(Segment::Close);
    }
}

#[derive(PartialEq)]
struct Key {
    text: String,
    runs: Vec<TextRun>,
    size: f32,
    w: f32,
    h: f32,
    align: String,
    vertical: String,
}
type Plan = Arc<Vec<(Hsla, Vec<Segment>)>>;
thread_local! {
    static CACHE:RefCell<Vec<(Key,Option<Plan>)>>=const { RefCell::new(Vec::new()) };
}

fn build(key: &Key, fonts: &mut FontSystem) -> Option<Plan> {
    let mut buffer = Buffer::new(fonts, Metrics::new(key.size, key.size * 1.16));
    buffer.set_size(fonts, Some(key.w), Some(key.h));
    let align = match key.align.as_str() {
        "left" => Align::Left,
        "right" => Align::Right,
        _ => Align::Center,
    };
    let mut at = 0;
    let mut spans = Vec::new();
    for (i, run) in key.runs.iter().enumerate() {
        let f = &run.font;
        let family = if f.family.as_ref() == ".SystemUIFont" {
            Family::SansSerif
        } else {
            Family::Name(f.family.as_ref())
        };
        let style = match f.style {
            FontStyle::Italic => Style::Italic,
            FontStyle::Oblique => Style::Oblique,
            _ => Style::Normal,
        };
        let attrs = Attrs::new()
            .family(family)
            .weight(Weight(f.weight.0 as u16))
            .style(style)
            .metadata(i);
        spans.push((key.text.get(at..at + run.len)?, attrs));
        at += run.len;
    }
    buffer.set_rich_text(fonts, spans, &Attrs::new(), Shaping::Advanced, Some(align));
    let height = buffer
        .layout_runs()
        .map(|r| r.line_top + r.line_height)
        .fold(0., f32::max);
    let offset = (key.h - height)
        * match key.vertical.as_str() {
            "flex-start" | "start" => 0.,
            "flex-end" | "end" => 1.,
            _ => 0.5,
        };
    let mut batches: Vec<(Hsla, Vec<Segment>)> = Vec::new();
    let mut total = 0;
    for line in buffer.layout_runs() {
        for glyph in line.glyphs {
            let font = fonts.get_font(glyph.font_id)?;
            let face = font.rustybuzz();
            let mut trace = Trace {
                pos: [
                    glyph.x + glyph.x_offset * glyph.font_size - key.w * 0.5,
                    offset + line.line_y + glyph.y - glyph.y_offset * glyph.font_size - key.h * 0.5,
                ],
                unit: glyph.font_size / face.units_per_em() as f32,
                commands: vec![],
            };
            if face
                .outline_glyph(GlyphId(glyph.glyph_id), &mut trace)
                .is_none()
            {
                if !line.text.get(glyph.start..glyph.end)?.trim().is_empty() {
                    return None;
                }
                continue;
            }
            let color = key.runs.get(glyph.metadata)?.color;
            total += trace.commands.len();
            if total > 18000 {
                return None;
            }
            if batches
                .last()
                .is_none_or(|(c, prev)| *c != color || prev.len() > 1400)
            {
                batches.push((color, Vec::new()));
            }
            batches.last_mut()?.1.extend(trace.commands);
        }
    }
    (!batches.is_empty()).then(|| Arc::new(batches))
}

pub fn rotated(layer: &Layer, scale: f32, degrees: f32, fonts: &WindowTextSystem) -> Option<Div> {
    if layer.text.len() > 4096 || layer.text.is_empty() || degrees.abs() < 0.01 {
        return None;
    }
    warm();
    let system = FONTS.get()?;
    let key = Key {
        text: layer.text.clone(),
        runs: layer.rich.animation_runs().to_vec(),
        size: layer.rich.label(layer, fonts).0.max(1.),
        w: layer.bounds[2],
        h: layer.bounds[3],
        align: layer.align.clone(),
        vertical: layer.vertical.clone(),
    };
    let plan = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, plan)) = cache.iter().find(|(candidate, _)| *candidate == key) {
            return plan.clone();
        }
        let mut fs = system.try_lock().ok()?;
        let plan = build(&key, &mut fs);
        if cache.len() == 8 {
            cache.remove(0);
        }
        cache.push((key, plan.clone()));
        plan
    })?;
    Some(
        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, win, _| {
                    let center =
                        bounds.origin + point(bounds.size.width * 0.5, bounds.size.height * 0.5);
                    for (ink, path) in plan.iter() {
                        let mut b = PathBuilder::fill();
                        for command in path {
                            match *command {
                                Segment::Move(p) => b.move_to(p),
                                Segment::Line(p) => b.line_to(p),
                                Segment::Quad(p, q) => b.curve_to(p, q),
                                Segment::Cubic(p, q, r) => b.cubic_bezier_to(p, q, r),
                                Segment::Close => b.close(),
                            }
                        }
                        b.scale(scale);
                        b.rotate(degrees);
                        b.translate(center);
                        if let Ok(p) = b.build() {
                            win.paint_path(p, *ink);
                        }
                    }
                },
            )
            .size_full(),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vector_glyphs_are_centered_and_font_coordinates_are_y_up() {
        let mut trace = Trace {
            unit: 0.5,
            pos: [20., 8.],
            commands: Vec::new(),
        };
        trace.move_to(2., 4.);
        trace.line_to(12., 8.);
        trace.quad_to(12., 1., 2., 4.);
        trace.close();
        assert!(matches!(trace.commands[0],Segment::Move(p) if p==point(px(21.),px(6.))));
        assert!(matches!(trace.commands[1],Segment::Line(p) if p==point(px(26.),px(4.))));
        assert!(matches!(trace.commands[2],Segment::Quad(_,ctrl) if ctrl==point(px(26.),px(7.5))));
        assert!(matches!(trace.commands[3], Segment::Close));
    }
}
