use super::layout::*;
use crate::{Desk, Layer, Screen, col};
use gpui::{prelude::*, *};
use std::{borrow::Cow, cell::RefCell, rc::Rc, sync::Arc};

#[derive(Clone, Default)]
pub struct Cache(Rc<RefCell<Vec<Option<Layer>>>>);
#[derive(Clone)]
pub struct Snapshot {
    layout: Arc<Layout>,
    title: String,
    total: usize,
    clocks: std::collections::HashMap<Option<String>, crate::planning::LiveTimer>,
    cache: Cache,
}

impl Desk {
    pub fn stage_snapshot(&self) -> Option<Snapshot> {
        let book = &self.designer.book;
        let layout = book.layouts.get(book.active?)?.clone();
        Some(self.stage_for(layout, self.designer.output_cache.clone()))
    }
    pub(super) fn stage_for(&self, layout: Arc<Layout>, cache: Cache) -> Snapshot {
        let show = self
            .screen
            .position
            .as_ref()
            .and_then(|(key, _)| self.project().shows.iter().find(|s| s.key == *key));
        let mut layout = layout;
        if layout
            .items
            .iter()
            .any(|item| item.kind == Kind::Label && item.label.contains('{'))
        {
            for item in &mut Arc::make_mut(&mut layout).items {
                if item.visible && item.kind == Kind::Label && item.label.contains('{') {
                    item.label = self.dynamic_text(&item.label);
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
            clocks,
            layout,
            cache,
            title: show.map(|s| s.name().to_owned()).unwrap_or_default(),
            total: show.map_or(0, |s| s.cues.len()),
        }
    }
}
impl Snapshot {
    pub fn has_output(&self) -> bool {
        self.layout.has_output()
    }
    fn text<'a>(&'a self, item: &'a Item, s: &'a Screen) -> Cow<'a, str> {
        use Kind::*;
        let c = s.current.as_deref();
        let next = s.next.as_deref();
        Cow::Borrowed(match item.kind {
            Current => c.map_or("", |c| &c.text),
            Next => next.map_or("", |c| &c.text),
            Notes => c.map_or("", |c| &c.notes),
            NextNotes => next.map_or("", |c| &c.notes),
            Group => c.map_or("", |c| &c.group),
            NextGroup => next.map_or("", |c| &c.group),
            Message => &s.overlay,
            Title => &self.title,
            Label => &item.label,
            Clock => return Cow::Owned(chrono::Local::now().format("%H:%M:%S").to_string()),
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
            Position | Output => "",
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
            let container = col()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(iw))
                .h(px(ih))
                .justify_center()
                .overflow_hidden();
            if item.kind == Kind::Output {
                let content = s.frame(iw.min(ih * 16. / 9.), fonts);
                root = root.child(container.items_center().child(content));
                continue;
            }
            if item.chords.enabled {
                let source = match item.kind {
                    Kind::Current => s.current.as_deref(),
                    Kind::Next => s.next.as_deref(),
                    _ => None,
                };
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
            let text = self.text(item, s);
            if text.is_empty() {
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
            let size = (size * scale).max(0.5);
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
