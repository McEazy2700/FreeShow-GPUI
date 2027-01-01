use super::model::{Canvas, Layout, Style};
use crate::{Cue, Layer, Screen, decoration::Panel, rich::Rich};
use gpui::{Div, WindowTextSystem, div, prelude::*, px, rgb};
use std::sync::Arc;

fn text(layer: &Layer) -> bool {
    layer.editable && layer.widget.is_none() && layer.image.is_none()
}
impl Style {
    fn compile(&self, cue: &Arc<Cue>, canvas: Canvas, scripture: bool) -> Arc<Cue> {
        let template = if scripture {
            self.scripture.as_ref().or(self.template.as_ref())
        } else {
            self.template.as_ref()
        };
        let y = canvas.y_factor();
        let scale = self.scale as f32 / 100.;
        let unstyled = self.layout == Layout::Source
            && self.family.is_none()
            && self.fg.is_none()
            && self.bold.is_none()
            && self.italic.is_none()
            && self.scale == 100
            && self.band.is_none()
            && template.is_none();
        if unstyled && y == 1. {
            return cue.clone();
        }
        let mut out = cue.as_ref().clone();
        let layers = Arc::make_mut(&mut out.layers);
        let count = layers.iter().filter(|l| text(l)).count().max(1) as f32;
        let mut index = 0;
        for l in layers {
            if text(l) {
                if let Some(t) = template {
                    t.apply(l, index);
                }
                let (top, height) = match self.layout {
                    Layout::Source => (0., 0.),
                    Layout::Lower => (740., 300.),
                    Layout::Upper => (40., 300.),
                    Layout::Center => (54., 972.),
                };
                if self.layout != Layout::Source {
                    let h = height / count;
                    l.bounds = [64., top + index as f32 * h, 1792., h];
                    l.align = "center".into();
                    l.vertical = "center".into();
                    l.panel = None;
                }
                index += 1;
                l.size = (l.size * scale).clamp(6., 400.);
                if let Some(name) = &self.family {
                    l.family = Some(name.clone());
                }
                if let Some(fg) = self.fg {
                    l.fg = fg;
                }
                if let Some(b) = self.bold {
                    l.bold = b;
                }
                if let Some(b) = self.italic {
                    l.italic = b;
                }
                if let Some(color) = self.band
                    && !l.text.trim().is_empty()
                {
                    l.panel = Panel::read(
                        &format!("background-color:#{color:06x}da;padding:10px;"),
                        l.bounds,
                    );
                }
                // A captured template replaces the source font. Individual overrides
                // retain all unaffected run colors, sizes, fonts and decorations.
                l.rich = if template.is_some() {
                    Rich::plain(l)
                } else {
                    l.rich.for_output(
                        scale,
                        self.fg,
                        self.bold,
                        self.italic,
                        self.layout != Layout::Source,
                        self.family.as_deref(),
                    )
                };
            }
            l.bounds[1] *= y;
            l.bounds[3] *= y;
        }
        Arc::new(out)
    }
}

struct Entry {
    source: Arc<Cue>,
    styled: Arc<Cue>,
    canvas: Canvas,
    scripture: bool,
}

#[derive(Default)]
pub struct Renderer {
    style: Style,
    current: Option<Entry>,
    previous: Option<Entry>,
}
impl Renderer {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            ..Default::default()
        }
    }
    pub fn set_style(&mut self, style: Style) {
        if self.style != style {
            *self = Self::new(style);
        }
    }
    #[cfg(test)]
    pub fn style(&self) -> &Style {
        &self.style
    }
    fn cue(
        style: &Style,
        cache: &mut Option<Entry>,
        source: &Option<Arc<Cue>>,
        canvas: Canvas,
        scripture: bool,
    ) -> Option<Arc<Cue>> {
        let Some(source) = source else {
            *cache = None;
            return None;
        };
        if let Some(hit) = cache
            && Arc::ptr_eq(&hit.source, source)
            && hit.canvas == canvas
            && hit.scripture == scripture
        {
            return Some(hit.styled.clone());
        }
        let styled = style.compile(source, canvas, scripture);
        *cache = Some(Entry {
            source: source.clone(),
            styled: styled.clone(),
            canvas,
            scripture,
        });
        Some(styled)
    }
    pub(super) fn prepare(&mut self, s: &Screen, canvas: Canvas) -> Screen {
        let mut scene = s.clone();
        scene.canvas = canvas;
        if self.style.bg.is_some() {
            scene.hide_bg = true;
            scene.motion = None;
            scene.camera_item = None;
        }
        scene.current = Self::cue(
            &self.style,
            &mut self.current,
            &s.current,
            canvas,
            s.scripture,
        );
        scene.previous = Self::cue(
            &self.style,
            &mut self.previous,
            &s.previous,
            canvas,
            s.previous_scripture,
        );
        scene
    }
    pub fn view(
        &mut self,
        s: &Screen,
        size: [f32; 2],
        scale: f32,
        fonts: &WindowTextSystem,
    ) -> Div {
        self.audience_view(s, size, scale, fonts, None)
    }
    pub(crate) fn audience_view(
        &mut self,
        s: &Screen,
        size: [f32; 2],
        scale: f32,
        fonts: &WindowTextSystem,
        desk: Option<&gpui::WeakEntity<crate::Desk>>,
    ) -> Div {
        let container = div()
            .relative()
            .flex_none()
            .w(px(size[0] * scale))
            .h(px(size[1] * scale))
            .overflow_hidden()
            .bg(rgb(0));
        let Some(rect) = self.style.bounds(size) else {
            return container;
        };
        let styled;
        let scene = if self.style == Style::default() {
            s
        } else {
            styled = self.prepare(s, rect.canvas);
            &styled
        };
        let w = rect.width * scale;
        let mut frame = scene.frame(w, fonts);
        if let Some(desk) = desk {
            frame = crate::macros::output::hit_regions(frame, scene, w, desk);
            frame = crate::usage::observe(frame, scene, w, desk);
        }
        container.child(
            frame
                .absolute()
                .left(px(rect.left * scale))
                .top(px(rect.top * scale)),
        )
    }
}
