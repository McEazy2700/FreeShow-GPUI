use super::{
    layout::*,
    sources::{Sources, Strip},
};
use crate::{Desk, Layer, Screen, col};
use gpui::{prelude::*, *};
use std::{borrow::Cow, cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone, Default)]
pub struct Cache(Rc<RefCell<Vec<Option<Layer>>>>);
#[derive(Clone)]
pub struct Snapshot {
    layout: Arc<Layout>,
    title: String,
    pub(super) chat: Arc<str>,
    total: usize,
    sources: Arc<Sources>,
    clocks: std::collections::HashMap<Option<String>, crate::planning::LiveTimer>,
    cache: Cache,
}

impl Snapshot {
    /// Linked fields are already resolved. Never evaluate them again against a guest project.
    pub(super) fn linked(
        layout: Arc<Layout>,
        sources: Arc<Sources>,
        cache: Cache,
        chat: Arc<str>,
    ) -> Self {
        Self {
            layout,
            sources,
            cache,
            chat,
            title: String::new(),
            total: 0,
            clocks: Default::default(),
        }
    }
}

impl Desk {
    pub fn stage_snapshot(&self) -> Option<Snapshot> {
        // Received text must bypass stage_for: it is literal display data,
        // never a dynamic expression to resolve against the guest project.
        if let Some((layout, sources, cache)) = self.designer.link.followed() {
            return Some(Snapshot::linked(
                layout,
                sources,
                cache,
                self.designer.posted.text.clone(),
            ));
        }
        let book = &self.designer.book;
        let layout = book.layouts.get(book.active?)?.clone();
        Some(self.stage_for(layout, self.designer.output_cache.clone()))
    }
    pub(super) fn stage_for(&self, layout: Arc<Layout>, cache: Cache) -> Snapshot {
        let show = self
            .screen
            .dynamic
            .as_ref()
            .map(|s| s.live_show())
            .or_else(|| {
                let key = &self.screen.position.as_ref()?.0;
                self.project()
                    .shows
                    .iter()
                    .find(|s| s.key == *key)
                    .map(Arc::as_ref)
            });
        let chat = self.designer.message_for(&layout);
        let mut layout = layout;
        if layout
            .items
            .iter()
            .any(|item| item.kind == Kind::Label && item.label.contains('{'))
        {
            let name = layout.name.clone();
            for item in &mut Arc::make_mut(&mut layout).items {
                if item.visible && item.kind == Kind::Label && item.label.contains('{') {
                    item.label = self.stage_dynamic_text(&item.label, &name);
                }
            }
        }
        let mut clocks = std::collections::HashMap::new();
        for item in layout
            .items
            .iter()
            .filter(|i| i.visible && i.kind == Kind::Timer)
        {
            if item.timer.is_none()
                && (self.screen.timer.is_some() || self.screen.named_timer.is_some())
            {
                continue;
            }
            if !clocks.contains_key(&item.timer)
                && let Some(clock) = self.planner.stage_clock(item.timer.as_deref())
            {
                clocks.insert(item.timer.clone(), clock);
            }
        }
        Snapshot {
            chat,
            clocks,
            sources: Arc::new(Sources::new(self, &layout, show)),
            layout,
            cache,
            title: show.map(|s| s.name().to_owned()).unwrap_or_default(),
            total: show.map_or(0, |s| s.cues.len()),
        }
    }
}
impl Snapshot {
    #[cfg(test)]
    pub(crate) fn name(&self) -> &str {
        &self.layout.name
    }
    pub(super) fn stage_frame(&self, screen: &Screen) -> super::link::mirror::Frame {
        super::link::mirror::Frame::capture(&self.layout, |i, item| self.text(i, item, screen))
            .with_previews(&self.layout, &self.sources)
    }
    pub fn has_output(&self) -> bool {
        self.layout.has_output()
    }
    fn text<'a>(&'a self, i: usize, item: &'a Item, s: &'a Screen) -> Cow<'a, str> {
        use Kind::*;
        let c = s.current.as_deref();
        let next = s.next.as_deref();
        Cow::Borrowed(match item.kind {
            Current | Next => self.sources.cues.get(&i).map_or("", |c| c.text.as_ref()),
            Notes | NextNotes => self.sources.cues.get(&i).map_or("", |c| c.notes.as_ref()),
            Group => c.map_or("", |c| &c.group),
            NextGroup => next.map_or("", |c| &c.group),
            Message => &s.overlay,
            Chat => &self.chat,
            Title => &self.title,
            Label => &item.label,
            Clock => {
                return Cow::Owned(
                    chrono::Local::now()
                        .format(crate::welcome::clock::pattern(true))
                        .to_string(),
                );
            }
            Timer => {
                if let Some(clock) = self.clocks.get(&item.timer) {
                    return Cow::Borrowed(&clock.label);
                }
                if item.timer.is_some() {
                    return Cow::Borrowed("—");
                }
                return Cow::Owned(s.clock());
            }
            Position if self.total > 0 => {
                return Cow::Owned(format!(
                    "{} / {}",
                    s.position.as_ref().map_or(0, |p| p.1 + 1),
                    self.total
                ));
            }
            Position | Output | Metronome => "",
        })
    }
    pub fn draw(&self, s: &Screen, width: f32, fonts: &WindowTextSystem) -> Div {
        let w = width.max(1.);
        let scale = w / 1920.;
        let mut root = div()
            .relative()
            .overflow_hidden()
            .flex_none()
            .w(px(w))
            .h(px(w * 9. / 16.))
            .bg(rgb(self.layout.background));
        let mut cache = self.cache.0.borrow_mut();
        cache.resize_with(self.layout.items.len(), || None);
        for (i, item) in self
            .layout
            .items
            .iter()
            .enumerate()
            .filter(|(_, v)| v.visible)
        {
            let [x, y, iw, ih] = item.rect.0.map(|v| v as f32 * scale);
            let o = &item.options;
            let mut container = col()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(iw))
                .h(px(ih))
                .overflow_hidden();
            container = match o.vertical {
                -1 => container.justify_start(),
                1 => container.justify_end(),
                _ => container.justify_center(),
            };
            if let Some(color) = o.panel {
                container = container.bg(rgb(color));
            }
            let source = self.sources.cues.get(&i).map(Arc::as_ref);
            let text = self.text(i, item, s);
            if self.layout.labels.enabled
                && (self.layout.labels.empty
                    || !text.is_empty()
                    || matches!(item.kind, Kind::Output | Kind::Metronome))
            {
                let size = (item.size as f32 * 0.38).clamp(13., 30.) * scale;
                container = container.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .text_size(px(size))
                        .line_height(px(size * 1.1))
                        .text_color(rgb(self.layout.labels.color))
                        .child(item.name()),
                );
            }
            if item.kind == Kind::Metronome {
                root = root.child(crate::metronome::render(container, item.fg));
                continue;
            }
            if item.kind == Kind::Output {
                let content = s.frame(iw.min(ih * 16. / 9.), fonts);
                root = root.child(container.items_center().child(content));
                continue;
            }
            if item.kind == Kind::Position {
                if o.tracker_name() == "Bar" {
                    let n = s.position.as_ref().map_or(0, |p| p.1 + 1);
                    let extent = (n as f32 / self.total.max(1) as f32).clamp(0., 1.);
                    root = root.child(
                        container
                            .bg(rgba(0xffffff30))
                            .child(div().h_full().w(px(iw * extent)).bg(rgb(o.accent()))),
                    );
                    continue;
                }
                if let Some(strip) = self.sources.strips.get(&i) {
                    root = root.child(container.child(strip.render(item, iw, ih, scale)));
                    continue;
                }
            }
            if let Some(widget) = self.sources.clocks.get(&i) {
                let mut layer = Layer::blank(i);
                layer.size = item.size as f32;
                layer.fg = item.fg;
                layer.bounds = item.rect.0.map(|v| v as f32);
                root = root.child(widget.render(&layer, container, w));
                continue;
            }
            if let Some(c) = source.filter(|_| matches!(item.kind, Kind::Current | Kind::Next)) {
                if o.media {
                    let visual = if item.offset() == 0 && !s.hide_bg {
                        s.motion.as_ref().map(|im| img(im.clone()))
                    } else {
                        None
                    }
                    .or_else(|| c.image.as_ref().map(|path| img(path.clone())));
                    if let Some(image) = visual {
                        container = container.child(
                            image
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        );
                    }
                }
                if o.keep_style && !item.chords.enabled {
                    let ww = iw.min(ih * 16. / 9.);
                    let body = crate::screen::items(
                        c,
                        ww,
                        Default::default(),
                        false,
                        !o.media,
                        fonts,
                        None,
                        None,
                    );
                    root = root.child(
                        container
                            .items_center()
                            .child(div().relative().w(px(ww)).h(px(ww * 9. / 16.)).child(body)),
                    );
                    continue;
                }
            }
            if item.chords.enabled {
                let frame = crate::chords::Frame {
                    width: iw,
                    height: ih,
                    font_size: item.size as f32 * scale,
                    color: item.fg,
                    bold: item.bold,
                    align: &item.align,
                    style: item.chords,
                };
                if let Some(sheet) = source.and_then(|c| frame.cue(c, fonts)) {
                    root = root.child(container.child(sheet));
                    continue;
                }
            }
            if text.is_empty() {
                root = root.child(container);
                continue;
            }
            let bounds = item.rect.0.map(|v| v as f32);
            let fg = if item.kind == Kind::Timer {
                self.clocks
                    .get(&item.timer)
                    .or(s.named_timer.as_ref())
                    .filter(|v| v.color != 0xffffff)
                    .map_or(item.fg, |v| v.color)
            } else {
                item.fg
            };
            // Shaping can dominate stage display cost. Reuse the fitted size
            // for unchanged text even when the clock ticks or video advances.
            let layer = cache[i].get_or_insert_with(|| Layer::blank(i));
            if layer.text != text
                || layer.bounds[2..] != bounds[2..]
                || layer.size != item.size as f32
                || layer.fg != fg
                || layer.bold != item.bold
            {
                layer.text = text.into_owned();
                layer.bounds = bounds;
                layer.fg = fg;
                layer.size = item.size as f32;
                layer.bold = item.bold;
                layer.rich = crate::rich::Rich::plain(layer);
            }
            let (size, label) = layer.rich.label(layer, fonts);
            let size = (if o.fixed { item.size as f32 } else { size } * scale).max(0.5);
            let align = match item.align.as_str() {
                "left" => TextAlign::Left,
                "right" => TextAlign::Right,
                _ => TextAlign::Center,
            };
            root = root.child(
                container.child(
                    div()
                        .w_full()
                        .text_align(align)
                        .text_color(rgb(fg))
                        .text_size(px(size))
                        .line_height(px(size * 1.15))
                        .child(label),
                ),
            );
        }
        root
    }
}

impl Strip {
    fn render(&self, item: &Item, w: f32, h: f32, scale: f32) -> Div {
        let vertical = h > w;
        let size = (item.size as f32 * scale).min(h * 0.82).max(1.);
        let len = self.items.len();
        let selected = self
            .items
            .iter()
            .position(|(_, active)| *active)
            .unwrap_or(0);
        let slots = if vertical {
            (h / (size * 1.3)) as usize
        } else {
            (w / (size * 2.25)) as usize
        };
        let count = slots.clamp(1, len.max(1));
        let first = selected
            .saturating_sub(count / 2)
            .min(len.saturating_sub(count));
        let strip = if vertical { col() } else { crate::row() };
        strip
            .size_full()
            .justify_center()
            .gap(px(6. * scale))
            .children(
                self.items
                    .iter()
                    .skip(first)
                    .take(count)
                    .map(|(name, active)| {
                        let fg = if *active {
                            item.options.accent()
                        } else {
                            item.fg
                        };
                        let width = if vertical {
                            w
                        } else {
                            w / count as f32 - 6. * scale
                        };
                        let font = size
                            .min(width / (name.chars().count().max(1) as f32 * 0.61))
                            .max(0.5);
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_center()
                            .text_color(rgb(fg))
                            .text_size(px(font))
                            .line_height(px(font * 1.1))
                            .when(*active, |v| v.font_weight(FontWeight::BOLD))
                            .child(name.clone())
                    }),
            )
    }
}
