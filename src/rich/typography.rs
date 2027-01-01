//! GPUI text runs support multiple fonts but only one point size per shaped
//! line. Lay out mixed-size runs at design resolution, then draw at the
//! actual window scale. Runs on the same row share a baseline.
use super::{Layer, Rich, css, spacing::Spacing};
use gpui::{Div, SharedString, TextRun, WindowTextSystem, canvas, div, point, prelude::*, px};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Metric {
    pub(super) points: f32,
    pub(super) align: f32,
    pub(super) spacing: Spacing,
}
impl Metric {
    pub(super) fn new(layer: &Layer, style: &str, align: &str, base: &str, gap: f32) -> Self {
        let points = css(style, "font-size")
            .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(layer.size)
            .clamp(6., 400.);
        let align = match css(align, "text-align").unwrap_or(&layer.align) {
            "left" | "start" => 0.,
            "right" | "end" => 1.,
            _ => 0.5,
        };
        Self {
            points,
            align,
            spacing: Spacing::read(style, base, points, gap),
        }
    }
}
#[derive(Debug)]
pub(super) struct Typography {
    pub(super) metrics: Vec<Metric>,
    layout: OnceLock<Arc<Layout>>,
}
impl Typography {
    pub(super) fn new(metrics: Vec<Metric>) -> Arc<Self> {
        Arc::new(Self {
            metrics,
            layout: OnceLock::new(),
        })
    }
}
#[derive(Debug)]
struct Piece {
    text: SharedString,
    style: TextRun,
    points: f32,
    x: f32,
    baseline: f32,
    spacing: Spacing,
}
#[derive(Debug, Default)]
struct Layout {
    pieces: Vec<Piece>,
    height: f32,
    width: f32,
}
impl Layout {
    fn build(
        source: &Layer,
        metrics: &[Metric],
        styles: &[TextRun],
        fonts: &WindowTextSystem,
    ) -> Self {
        let mut result = Self::default();
        let max_width = inner_width(source);
        let mut offset = 0;
        let mut first = 0;
        let mut width = 0f32;
        let mut height = 0f32;
        let mut leading = 0f32;
        let mut align = 0.5;
        let finish =
            |result: &mut Self, first: usize, width: f32, height: f32, leading: f32, align: f32| {
                let x = (max_width - width) * align;
                for piece in &mut result.pieces[first..] {
                    piece.x += x;
                    piece.baseline = result.height + height * 0.33 + leading * 0.5;
                }
                result.width = result.width.max(width);
                result.height += leading;
            };
        let mut can_break = false;
        for (style, m) in styles.iter().zip(metrics) {
            let span = &source.text[offset..offset + style.len];
            offset += style.len;
            for (i, part) in span.split('\n').enumerate() {
                if i > 0 {
                    finish(
                        &mut result,
                        first,
                        width,
                        if height == 0. { m.points } else { height },
                        if leading == 0. {
                            m.points * m.spacing.line
                        } else {
                            leading
                        },
                        align,
                    );
                    result.height += m.spacing.gap;
                    leading = 0.;
                    first = result.pieces.len();
                    height = 0.;
                    width = 0.;
                    can_break = false;
                }
                for token in part.split_inclusive(char::is_whitespace) {
                    if token.is_empty() {
                        continue;
                    }
                    let text = SharedString::new(token);
                    let style = TextRun {
                        len: token.len(),
                        ..style.clone()
                    };
                    let mut shape = fonts.shape_line(
                        text.clone(),
                        px(m.points),
                        std::slice::from_ref(&style),
                        None,
                    );
                    m.spacing.apply(&mut shape, 1.);
                    let size = f32::from(shape.width);
                    if !m.spacing.nowrap && can_break && width + size > max_width && width > 0. {
                        finish(&mut result, first, width, height, leading, align);
                        first = result.pieces.len();
                        height = 0.;
                        leading = 0.;
                        width = 0.;
                    }
                    if first == result.pieces.len() {
                        align = m.align;
                    }
                    height = height.max(m.points);
                    leading = leading.max(m.points * m.spacing.line);
                    result.pieces.push(Piece {
                        text,
                        style,
                        points: m.points,
                        x: width,
                        baseline: 0.,
                        spacing: m.spacing,
                    });
                    width += size;
                    can_break = token.ends_with(char::is_whitespace);
                }
            }
        }
        finish(&mut result, first, width, height, leading, align);
        result
    }
}
fn inner_width(layer: &Layer) -> f32 {
    let padding = layer
        .panel
        .as_ref()
        .map_or(0., |p| p.padding[1] + p.padding[3]);
    (layer.bounds[2] - padding).max(1.)
}
impl Rich {
    pub(crate) fn typeset(&self, layer: &Layer, fonts: &WindowTextSystem) -> Option<Div> {
        let info = self.typography.as_ref()?;
        let plan = info
            .layout
            .get_or_init(|| Arc::new(Layout::build(layer, &info.metrics, &self.runs, fonts)))
            .clone();
        let design = inner_width(layer);
        let vertical = match layer.vertical.as_str() {
            "flex-end" | "end" => 1.,
            "flex-start" | "start" => 0.,
            _ => 0.5,
        };
        Some(
            div().size_full().child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, win, cx| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        let scale = (width / design)
                            .min(height / plan.height.max(1.))
                            .min(width / plan.width.max(1.));
                        if !scale.is_finite() || scale <= 0. {
                            return;
                        }
                        let origin = bounds.origin
                            + point(
                                px((width - design * scale) * 0.5),
                                px((height - plan.height * scale) * vertical),
                            );
                        for piece in &plan.pieces {
                            let mut face = win.text_system().shape_line(
                                piece.text.clone(),
                                px((scale * piece.points).max(0.5)),
                                std::slice::from_ref(&piece.style),
                                None,
                            );
                            piece.spacing.apply(&mut face, scale);
                            let line_height = face.ascent + face.descent;
                            let pos = origin
                                + point(
                                    px(piece.x * scale),
                                    px(piece.baseline * scale) - face.ascent,
                                );
                            let _ = face.paint_background(pos, line_height, win, cx);
                            let _ = face.paint(pos, line_height, win, cx);
                        }
                    },
                )
                .size_full(),
            ),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::Layer;
    use serde_json::json;
    #[test]
    fn trailing_highlight_uses_local_glyph_coordinates() {
        let mut item = crate::show::make_item("");
        item["lines"][0]["text"] = serde_json::json!([{"value":"Plain "},{"value":"MARK","style":"background-color:rgba(50, 98, 216, 0.5);"}]);
        let layer = crate::show::Layer::read(0, &item);
        assert!(layer.rich.typography.is_some());
        assert_eq!(layer.rich.runs[1].background_color.unwrap().a, 0.5);
        item["lines"][0]["text"][1]["style"] = serde_json::json!("background-color:transparent;");
        let layer = crate::show::Layer::read(0, &item);
        assert!(layer.rich.typography.is_none());
        assert!(layer.rich.runs[1].background_color.is_none());
    }
    #[test]
    fn preserves_size_through_prefix_and_dynamic_text() {
        let l = Layer::read(
            0,
            &json!({"lines":[{"text":[{"value":"α","style":"font-size:82px;"},{"value":"{n}","style":"font-size:36px;"}]},{"text":[{"value":"End"}],"align":"text-align:right;"}]}),
        );
        let (text, styled) = l.rich.substitute(&l.text, &[(2..5, "⭐".into())]);
        assert_eq!(text, "α⭐\nEnd");
        let info = styled.typography.as_ref().unwrap();
        assert_eq!(info.metrics[1].points, 36.);
        assert_eq!(info.metrics.last().unwrap().align, 1.);
        assert_eq!(styled.prefix(5).typography.unwrap().metrics.len(), 2);
    }
}
