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

static LOADING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn warming() -> bool {
    LOADING.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn warm() {
    START.call_once(|| {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                LOADING.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        LOADING.store(true, std::sync::atomic::Ordering::Release);
        let loading = Reset;
        let _ = std::thread::Builder::new()
            .name("animation-fonts".into())
            .spawn(move || {
                let _loading = loading;
                let _ = FONTS.set(Mutex::new(FontSystem::new()));
            });
    });
}

#[derive(Clone, Copy)]
pub(crate) enum Segment {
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
    metrics: Option<Vec<[f32; 4]>>,
    size: f32,
    w: f32,
    h: f32,
    align: String,
    vertical: String,
}
pub(crate) type Plan = Arc<Vec<(Hsla, Vec<Segment>)>>;
thread_local! {
    static CACHE:RefCell<Vec<(Key,Option<Plan>)>>=const { RefCell::new(Vec::new()) };
}

fn bar(batches: &mut Vec<(Hsla, Vec<Segment>)>, color: Hsla, x: f32, y: f32, w: f32, h: f32) {
    if w <= 0. || h <= 0. {
        return;
    }
    if batches
        .last()
        .is_none_or(|(ink, segments)| *ink != color || segments.len() >= 1400)
    {
        batches.push((color, Vec::new()))
    }
    if let Some((_, path)) = batches.last_mut() {
        path.extend([
            Segment::Move(point(px(x), px(y))),
            Segment::Line(point(px(x + w), px(y))),
            Segment::Line(point(px(x + w), px(y + h))),
            Segment::Line(point(px(x), px(y + h))),
            Segment::Close,
        ])
    }
}

fn build(key: &Key, fonts: &mut FontSystem) -> Option<Plan> {
    let mut buffer = Buffer::new(fonts, Metrics::new(key.size, key.size * 1.16));
    // Lay out all lines before fitting. A height-bound Cosmic buffer
    // silently omits the last lines of a tall or mixed-size slide.
    buffer.set_size(fonts, Some(key.w), None);
    let align = match key.align.as_str() {
        "left" | "start" => 0.,
        "right" | "end" => 1.,
        _ => 0.5,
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
        let attrs = if let Some(metrics) = &key.metrics {
            let [size, _, line, letter] = *metrics.get(i)?;
            attrs
                .metrics(Metrics::new(size, size * line))
                .letter_spacing(letter / size)
        } else {
            attrs
        };
        spans.push((key.text.get(at..at + run.len)?, attrs));
        at += run.len;
    }
    buffer.set_rich_text(
        fonts,
        spans,
        &Attrs::new(),
        Shaping::Advanced,
        Some(Align::Left),
    );
    let height = buffer
        .layout_runs()
        .map(|r| r.line_top + r.line_height)
        .fold(0., f32::max);
    let widest = buffer.layout_runs().map(|r| r.line_w).fold(0., f32::max);
    let fit = (key.h / height.max(1.)).min(key.w / widest.max(1.)).min(1.);
    let offset = (key.h - height * fit)
        * match key.vertical.as_str() {
            "flex-start" | "start" => 0.,
            "flex-end" | "end" => 1.,
            _ => 0.5,
        };
    let mut batches: Vec<(Hsla, Vec<Segment>)> = Vec::new();
    let mut total = 0;
    let mut backgrounds = Vec::new();
    let mut markings = Vec::new();
    for line in buffer.layout_runs() {
        let align = line
            .glyphs
            .first()
            .and_then(|g| key.metrics.as_ref()?.get(g.metadata))
            .map_or(align, |m| m[1]);
        let start = (key.w - line.line_w * fit) * align - key.w * 0.5;
        let baseline = offset + line.line_y * fit - key.h * 0.5;
        for glyph in line.glyphs {
            let run = key.runs.get(glyph.metadata)?;
            let x = start + glyph.x * fit;
            let advance = glyph.w * fit;
            if let Some(bg) = run.background_color {
                bar(
                    &mut backgrounds,
                    bg,
                    x,
                    offset + line.line_top * fit - key.h * 0.5,
                    advance,
                    line.line_height * fit,
                );
                total += 5;
            }
            if let Some(underline) = run.underline {
                bar(
                    &mut markings,
                    underline.color.unwrap_or(run.color),
                    x,
                    baseline + glyph.font_size * fit * 0.1,
                    advance,
                    f32::from(underline.thickness) * fit,
                );
                total += 5;
            }
            if let Some(strike) = run.strikethrough {
                bar(
                    &mut markings,
                    strike.color.unwrap_or(run.color),
                    x,
                    baseline - glyph.font_size * fit * 0.3,
                    advance,
                    f32::from(strike.thickness) * fit,
                );
                total += 5;
            }
            if total > 18000 {
                return None;
            }
            let font = fonts.get_font(glyph.font_id)?;
            let face = font.rustybuzz();
            let mut trace = Trace {
                pos: [
                    x + glyph.x_offset * glyph.font_size * fit,
                    baseline + (glyph.y - glyph.y_offset * glyph.font_size) * fit,
                ],
                unit: glyph.font_size * fit / face.units_per_em() as f32,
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
            let color = run.color;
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
    if !backgrounds.is_empty() {
        backgrounds.append(&mut batches);
        batches = backgrounds;
    }
    batches.append(&mut markings);
    (!batches.is_empty()).then(|| Arc::new(batches))
}

// Export on a worker using the same run shaping and paths as the native
// viewer. The export cache is separate so a file write never contends with
// projecting the current slide.
pub(crate) fn print_paths(layer: &Layer, w: f32, h: f32, fonts: &mut FontSystem) -> Option<Plan> {
    if layer.text.is_empty() || layer.text.len() > 4096 {
        return None;
    }
    build(
        &Key {
            text: layer.text.clone(),
            runs: layer.rich.animation_runs().to_vec(),
            metrics: layer.rich.animation_metrics(),
            size: layer.size.clamp(1., 1000.),
            w,
            h,
            align: layer.align.clone(),
            vertical: layer.vertical.clone(),
        },
        fonts,
    )
}

pub fn rotated(layer: &Layer, scale: f32, degrees: f32, fonts: &WindowTextSystem) -> Option<Div> {
    if layer.text.len() > 4096 || layer.text.is_empty() || degrees.abs() < 0.01 {
        return None;
    }
    warm();
    let system = FONTS.get()?;
    let [top, right, bottom, left] = layer.panel.as_ref().map_or([0.; 4], |p| p.padding);
    let size = layer.rich.animation_size(layer, fonts);
    let w = (layer.bounds[2] - left - right).max(1.);
    let h = (layer.bounds[3] - top - bottom).max(1.);
    let plan = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        // Compare borrowed text and style runs first. At rest, painting a
        // repeated slide or thumbnail should not clone an entire label.
        if let Some((_, plan)) = cache.iter().find(|(key, _)| {
            key.size == size
                && key.w == w
                && key.h == h
                && key.text == layer.text
                && key.align == layer.align
                && key.vertical == layer.vertical
                && key.runs.as_slice() == layer.rich.animation_runs()
                && layer.rich.animation_metrics_match(key.metrics.as_deref())
        }) {
            return plan.clone();
        }
        let key = Key {
            text: layer.text.clone(),
            runs: layer.rich.animation_runs().to_vec(),
            metrics: layer.rich.animation_metrics(),
            size,
            w,
            h,
            align: layer.align.clone(),
            vertical: layer.vertical.clone(),
        };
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
                        if left != right || top != bottom {
                            b.translate(point(px((left - right) * 0.5), px((top - bottom) * 0.5)));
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
