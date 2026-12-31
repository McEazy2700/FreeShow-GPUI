//! Resolve text at paint time, without placing private drafts, subtitle paths
//! or API credentials in the show, cue text, exports or remote metadata.
use super::Display;
use crate::{
    V,
    decoration::paint,
    show::{Layer, css, string},
};
use gpui::{
    App, Div, FontStyle, FontWeight, IntoElement, RenderOnce, SharedString, StyledText, TextAlign,
    TextRun, Window, div, font, prelude::*, px, rgb, rgba,
};
use std::sync::{Arc, Mutex, Weak};

#[derive(Debug)]
struct Fit {
    text: Weak<str>,
    size: [f32; 2],
    points: f32,
}
#[derive(Clone, Debug)]
pub struct Caption {
    pub(super) seconds: u8,
    pub(super) points: f32,
    pub(super) run: TextRun,
    pub(super) align: TextAlign,
    pub(super) demo: bool,
    fit: Arc<Mutex<Option<Fit>>>,
}
impl Caption {
    pub(crate) fn read(item: &V) -> Self {
        let data = &item["captions"];
        let style = string(&data["style"]);
        let attr = |key| css(style, key);
        let seconds = data["showtime"]
            .as_f64()
            .or_else(|| string(&data["showtime"]).parse().ok())
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or(5.)
            .round()
            .clamp(1., 60.) as u8;
        let points = attr("font-size")
            .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(64.)
            .clamp(12., 180.);
        let color = attr("color")
            .and_then(paint)
            .unwrap_or_else(|| rgb(0xffffff));
        let bg = attr("background-color")
            .or_else(|| attr("background"))
            .and_then(paint)
            .unwrap_or_else(|| rgba(0x000000cd));
        let family = attr("font-family")
            .and_then(|s| s.split(',').next())
            .map(|s| s.trim_matches([' ', '\'', '"']))
            .filter(|s| !s.is_empty() && s.len() <= 96 && !s.contains(['(', ')', '/', '\\']))
            .unwrap_or(".SystemUIFont");
        let mut f = font(family.to_owned());
        f.weight = match attr("font-weight") {
            Some("bold") | None => FontWeight::BOLD,
            Some(value) => FontWeight(value.parse::<u16>().unwrap_or(400).clamp(100, 900) as f32),
        };
        if matches!(attr("font-style"), Some("italic" | "oblique")) {
            f.style = FontStyle::Italic;
        }
        let run = TextRun {
            font: f,
            len: 0,
            color: color.into(),
            background_color: Some(bg.into()),
            underline: None,
            strikethrough: None,
        };
        Self {
            seconds,
            points,
            run,
            align: match attr("text-align") {
                Some("left") => TextAlign::Left,
                Some("right") => TextAlign::Right,
                _ => TextAlign::Center,
            },
            demo: false,
            fit: Default::default(),
        }
    }
    pub fn render(&self, layer: &Layer, view: Div, width: f32) -> Div {
        view.child(Label {
            item: self.clone(),
            size: [layer.bounds[2], layer.bounds[3]],
            scale: width / 1920.,
        })
    }
    fn fit(
        &self,
        window: &Window,
        text: &Arc<str>,
        label: &SharedString,
        run: &TextRun,
        size: [f32; 2],
    ) -> f32 {
        let key = Arc::downgrade(text);
        if let Ok(cache) = self.fit.lock()
            && let Some(f) = cache.as_ref()
            && f.size == size
            && f.text.ptr_eq(&key)
        {
            return f.points;
        }
        let fits = |pt: f32| {
            let Ok(lines) = window.text_system().shape_text(
                label.clone(),
                px(pt),
                std::slice::from_ref(run),
                Some(px(size[0] * 0.97)),
                None,
            ) else {
                return false;
            };
            let mut count = 0;
            for line in &lines {
                if line.wrap_boundaries.is_empty()
                    && f32::from(line.unwrapped_layout.width) > size[0] * 0.98
                {
                    return false;
                }
                count += 1 + line.wrap_boundaries.len();
            }
            pt * 1.22 * count as f32 <= size[1]
        };
        let mut points = self.points;
        if !fits(points) {
            let mut low = 0.1;
            for _ in 0..10 {
                let middle = (low + points) * 0.5;
                if fits(middle) {
                    low = middle;
                } else {
                    points = middle;
                }
            }
            points = low;
        }
        if let Ok(mut cache) = self.fit.lock() {
            *cache = Some(Fit {
                text: key,
                size,
                points,
            });
        }
        points
    }
}

#[derive(IntoElement)]
struct Label {
    item: Caption,
    size: [f32; 2],
    scale: f32,
}
impl RenderOnce for Label {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let empty = div()
            .flex()
            .flex_col()
            .size_full()
            .justify_center()
            .overflow_hidden();
        let maybe = if self.item.demo {
            Some(Arc::<str>::from("Caption preview"))
        } else {
            cx.try_global::<Display>()
                .and_then(|d| d.visible(self.item.seconds))
        };
        let Some(text) = maybe else {
            return empty;
        };
        let label = SharedString::from(text.to_string());
        let mut run = self.item.run.clone();
        run.len = label.len();
        let n = self.item.fit(w, &text, &label, &run, self.size) * self.scale;
        // GPUI's StyledText paints the glyph run only. Paint a separate
        // line box so even a translucent backdrop is composited just once.
        let empty = match self.item.align {
            TextAlign::Left => empty.items_start(),
            TextAlign::Center => empty.items_center(),
            TextAlign::Right => empty.items_end(),
        };
        empty.child(
            div()
                .max_w_full()
                .when_some(run.background_color.take(), |v, color| v.bg(color))
                .text_align(self.item.align)
                .text_size(px(n.max(0.1)))
                .line_height(px((n * 1.22).max(0.1)))
                .child(StyledText::new(label).with_runs(vec![run])),
        )
    }
}
