//! Keep inline font attributes in UTF-8 byte runs as expected by GPUI. Fitting
//! uses the same text shaper as drawing and is cached at slide design resolution.
mod case;
#[path = "styles/runs.rs"]
mod output_runs;
mod spacing;
mod typography;
use crate::show::{Layer, css, string};
use case::{Case, Plan};
use gpui::{
    FontStyle, FontWeight, Hsla, StrikethroughStyle, StyledText, TextRun, UnderlineStyle,
    WindowTextSystem, font, px, rgb,
};
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use typography::{Metric, Typography};

#[derive(Debug, Clone, Default)]
pub struct Rich {
    casing: Option<Arc<Plan>>,
    typography: Option<Arc<Typography>>,
    runs: Arc<Vec<TextRun>>,
    size: Arc<OnceLock<f32>>,
}
fn ink(style: &str, default: u32) -> Hsla {
    crate::decoration::paint(style)
        .unwrap_or_else(|| rgb(default))
        .into()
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
            .and_then(crate::decoration::paint)
            .filter(|paint| paint.a > 0.)
            .map(Into::into),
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
    pub(crate) fn run_bytes(&self) -> usize {
        self.runs.capacity() * std::mem::size_of::<TextRun>()
    }
    pub(crate) fn animation_runs(&self) -> &[TextRun] {
        &self.runs
    }
    pub(crate) fn animation_metrics(&self) -> Option<Vec<[f32; 4]>> {
        self.typography.as_ref().map(|t| {
            t.metrics
                .iter()
                .map(|m| [m.points, m.align, m.spacing.line, m.spacing.letter])
                .collect()
        })
    }
    pub(crate) fn animation_metrics_match(&self, candidate: Option<&[[f32; 4]]>) -> bool {
        match (&self.typography, candidate) {
            (None, None) => true,
            (Some(info), Some(old)) => info
                .metrics
                .iter()
                .map(|m| [m.points, m.align, m.spacing.line, m.spacing.letter])
                .eq(old.iter().copied()),
            _ => false,
        }
    }
    pub(crate) fn animation_size(&self, layer: &Layer, fonts: &WindowTextSystem) -> f32 {
        self.size
            .get()
            .copied()
            .unwrap_or_else(|| self.label(layer, fonts).0)
            .max(1.)
    }
    // Substitutions inherit the style of the opening brace, even when a
    // placeholder crosses a run boundary. Walk the run lengths only once.
    pub fn substitute(
        &self,
        source: &str,
        edits: &[(std::ops::Range<usize>, String)],
    ) -> (String, Self) {
        let mut output = String::new();
        let mut runs = vec![];
        let mut metrics = vec![];
        let mut cases = Vec::new();
        let mut styles = self.runs.iter().enumerate();
        let mut style = styles.next();
        let mut end = style.map_or(0, |(_, s)| s.len);
        let mut pos = 0;
        for (range, value) in edits
            .iter()
            .map(|(r, v)| (r.clone(), v.as_str()))
            .chain(std::iter::once((source.len()..source.len(), "")))
        {
            while pos < range.start {
                while pos >= end && style.is_some() {
                    style = styles.next();
                    end += style.map_or(0, |(_, s)| s.len);
                }
                let Some((index, s)) = style else {
                    break;
                };
                let stop = range.start.min(end);
                output.push_str(&source[pos..stop]);
                if let Some(info) = &self.typography {
                    metrics.push(info.metrics[index]);
                }
                if let Some(plan) = &self.casing {
                    cases.push(plan.cases[index]);
                }
                runs.push(TextRun {
                    len: stop - pos,
                    ..s.clone()
                });
                pos = stop;
            }
            while pos >= end && style.is_some() {
                style = styles.next();
                end += style.map_or(0, |(_, s)| s.len);
            }
            if let Some((index, s)) = style
                && !value.is_empty()
            {
                output.push_str(value);
                if let Some(info) = &self.typography {
                    metrics.push(info.metrics[index]);
                }
                if let Some(plan) = &self.casing {
                    cases.push(plan.cases[index]);
                }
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
                casing: Plan::new(cases),
                typography: self.typography.as_ref().map(|_| Typography::new(metrics)),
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
            casing: self
                .casing
                .as_ref()
                .and_then(|plan| Plan::new(plan.cases[..runs.len()].to_vec())),
            typography: self
                .typography
                .as_ref()
                .map(|info| Typography::new(info.metrics[..runs.len()].to_vec())),
            runs: Arc::new(runs),
            size: Default::default(),
        }
    }
    pub fn parse(layer: &Layer, item: &Value) -> Self {
        let mut runs = vec![];
        let mut metrics = Vec::new();
        let mut cases = Vec::new();
        let style = string(&item["style"]);
        let inherited = Case::read(style, Case::Original);
        // Position and size alone never affect run spacing.
        let base = if style.contains("-spacing")
            || style.contains("line-height")
            || style.contains("white-space")
        {
            style
        } else {
            ""
        };
        let gap = item["specialStyle"]["lineGap"]
            .as_f64()
            .or_else(|| string(&item["specialStyle"]["lineGap"]).parse().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(0.)
            .clamp(0., 500.) as f32;
        let default = Metric::new(layer, "", "", "", 0.);
        let newline = if gap == 0. && !base.contains("line-height") {
            default
        } else {
            Metric::new(layer, "", "", base, gap)
        };
        for (i, line) in item["lines"].as_array().into_iter().flatten().enumerate() {
            if i > 0 {
                metrics.push(newline);
                if !cases.is_empty() {
                    cases.push(Case::Original);
                }
                runs.push(run(layer, "", 1));
            }
            for span in line["text"].as_array().into_iter().flatten() {
                let len = string(&span["value"]).len();
                if len > 0 {
                    let mode = Case::read(string(&span["style"]), inherited);
                    if mode != Case::Original || !cases.is_empty() {
                        cases.resize(runs.len(), Case::Original);
                        cases.push(mode);
                    }
                    metrics.push(Metric::new(
                        layer,
                        string(&span["style"]),
                        string(&line["align"]),
                        base,
                        gap,
                    ));
                    runs.push(run(layer, string(&span["style"]), len));
                }
            }
        }
        debug_assert_eq!(runs.iter().map(|r| r.len).sum::<usize>(), layer.text.len());
        Self {
            casing: Plan::new(cases),
            // GPUI 0.2.2 paints the final background up to the unaligned
            // line end. Centered/right-aligned runs can therefore disappear.
            // Use the positioned layout where every token has its own origin.
            typography: (metrics.iter().any(|m| *m != default)
                || runs.iter().any(|run| run.background_color.is_some()))
            .then(|| Typography::new(metrics)),
            runs: Arc::new(runs),
            size: Default::default(),
        }
    }
    pub fn plain(layer: &Layer) -> Self {
        Self {
            casing: None,
            typography: None,
            runs: Arc::new(vec![run(layer, "", layer.text.len())]),
            size: Default::default(),
        }
    }
    pub fn label(&self, l: &Layer, fonts: &WindowTextSystem) -> (f32, StyledText) {
        let value: gpui::SharedString = l.text.clone().into();
        let size = *self.size.get_or_init(|| {
            let [_, _, mut width, mut height] = l.bounds;
            if let Some(panel) = &l.panel {
                let [t, r, b, left] = panel.padding;
                width = (width - left - r).max(1.);
                height = (height - t - b).max(1.);
            }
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
