//! Keep inline font attributes in UTF-8 byte runs as expected by GPUI. Fitting
//! uses the same text shaper as drawing and is cached at slide design resolution.
use crate::show::{Layer, color, css, string};
use gpui::{
    FontStyle, FontWeight, Hsla, StrikethroughStyle, StyledText, TextRun, UnderlineStyle,
    WindowTextSystem, font, px, rgb,
};
use serde_json::Value;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Default)]
pub struct Rich {
    runs: Arc<Vec<TextRun>>,
    size: Arc<OnceLock<f32>>,
}
fn ink(style: &str, default: u32) -> Hsla {
    let s = style.trim();
    if let Some(value) = s.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let mut channels = value.split(',').map(|s| s.trim().parse::<u8>());
        if let (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) =
            (channels.next(), channels.next(), channels.next())
        {
            return rgb(u32::from_be_bytes([0, r, g, b])).into();
        }
    }
    rgb(color(s, default)).into()
}
fn run(l: &Layer, style: &str, len: usize) -> TextRun {
    let family = css(style, "font-family")
        .and_then(|f| f.split(',').next())
        .map(|f| f.trim_matches([' ', '\'', '"']))
        .or(l.family.as_deref())
        .unwrap_or(".SystemUIFont");
    let mut f = font(family.to_owned());
    f.weight = match css(style, "font-weight") {
        Some("bold") => FontWeight::BOLD,
        Some(s) => FontWeight(s.parse::<u16>().unwrap_or(400).clamp(100, 900) as f32),
        None if l.bold => FontWeight::BOLD,
        _ => FontWeight::NORMAL,
    };
    if css(style, "font-style").map_or(l.italic, |v| v == "italic" || v == "oblique") {
        f.style = FontStyle::Italic;
    }
    let decoration = css(style, "text-decoration")
        .or_else(|| css(style, "text-decoration-line"))
        .unwrap_or("");
    TextRun {
        len,
        font: f,
        color: ink(css(style, "color").unwrap_or(""), l.fg),
        background_color: css(style, "background-color")
            .filter(|s| s.starts_with('#') || s.starts_with("rgb("))
            .map(|s| ink(s, 0)),
        underline: decoration.contains("underline").then_some(UnderlineStyle {
            thickness: px(1.),
            color: None,
            wavy: false,
        }),
        strikethrough: decoration
            .contains("line-through")
            .then_some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            }),
    }
}
impl Rich {
    // Substitutions inherit the style of the opening brace, even when a
    // placeholder crosses a run boundary. Walk the run lengths only once.
    pub fn substitute(
        &self,
        source: &str,
        edits: &[(std::ops::Range<usize>, String)],
    ) -> (String, Self) {
        let mut output = String::new();
        let mut runs = vec![];
        let mut styles = self.runs.iter();
        let mut style = styles.next();
        let mut end = style.map_or(0, |s| s.len);
        let mut pos = 0;
        for (range, value) in edits
            .iter()
            .map(|(r, v)| (r.clone(), v.as_str()))
            .chain(std::iter::once((source.len()..source.len(), "")))
        {
            while pos < range.start {
                while pos >= end && style.is_some() {
                    style = styles.next();
                    end += style.map_or(0, |s| s.len);
                }
                let Some(s) = style else {
                    break;
                };
                let stop = range.start.min(end);
                output.push_str(&source[pos..stop]);
                runs.push(TextRun {
                    len: stop - pos,
                    ..s.clone()
                });
                pos = stop;
            }
            while pos >= end && style.is_some() {
                style = styles.next();
                end += style.map_or(0, |s| s.len);
            }
            if let Some(s) = style
                && !value.is_empty()
            {
                output.push_str(value);
                runs.push(TextRun {
                    len: value.len(),
                    ..s.clone()
                });
            }
            pos = range.end;
        }
        (
            output,
            Self {
                runs: Arc::new(runs),
                size: Default::default(),
            },
        )
    }

    pub fn prefix(&self, mut len: usize) -> Self {
        let mut runs = vec![];
        for run in self.runs.iter() {
            if len == 0 {
                break;
            }
            let mut piece = run.clone();
            piece.len = piece.len.min(len);
            len -= piece.len;
            runs.push(piece);
        }
        Self {
            runs: Arc::new(runs),
            size: Default::default(),
        }
    }
    pub fn parse(layer: &Layer, item: &Value) -> Self {
        let mut runs = vec![];
        for (i, line) in item["lines"].as_array().into_iter().flatten().enumerate() {
            if i > 0 {
                runs.push(run(layer, "", 1));
            }
            for span in line["text"].as_array().into_iter().flatten() {
                let len = string(&span["value"]).len();
                if len > 0 {
                    runs.push(run(layer, string(&span["style"]), len));
                }
            }
        }
        debug_assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), layer.text.len());
        Self {
            runs: Arc::new(runs),
            size: Default::default(),
        }
    }
    pub fn plain(layer: &Layer) -> Self {
        Self {
            runs: Arc::new(vec![run(layer, "", layer.text.len())]),
            size: Default::default(),
        }
    }
    pub fn label(&self, l: &Layer, fonts: &WindowTextSystem) -> (f32, StyledText) {
        let value: gpui::SharedString = l.text.clone().into();
        let size = *self.size.get_or_init(|| {
            let [_, _, width, height] = l.bounds;
            let fits = |pt: f32| {
                let Ok(lines) = fonts.shape_text(
                    value.clone(),
                    px(pt),
                    &self.runs,
                    Some(px(width * 0.975)),
                    None,
                ) else {
                    return false;
                };
                if lines.iter().any(|line| {
                    !line.text.contains(char::is_whitespace)
                        && f32::from(line.unwrapped_layout.width) > width * 0.965
                }) {
                    return false;
                }
                let n = lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum::<usize>();
                n as f32 * pt * 1.18 <= height
            };
            if fits(l.size) {
                return l.size;
            }
            let mut low = 0.1;
            let mut high = l.size;
            for _ in 0..10 {
                let mid = (low + high) * 0.5;
                if fits(mid) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            low
        });
        (
            size,
            StyledText::new(value).with_runs(self.runs.as_ref().clone()),
        )
    }
}
