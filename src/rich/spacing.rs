//! Adjust positioned glyph clusters, leaving shaping and font fallback to GPUI.
//! Do not split combining marks or re-shape one Unicode scalar at a time.
use super::css;
use gpui::{LineLayout, ShapedLine, px};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spacing {
    pub letter: f32,
    pub word: f32,
    pub line: f32,
    pub gap: f32,
    pub nowrap: bool,
}
impl Default for Spacing {
    fn default() -> Self {
        Self {
            letter: 0.,
            word: 0.,
            line: 1.2,
            gap: 0.,
            nowrap: false,
        }
    }
}
impl Spacing {
    pub(super) fn read(style: &str, base: &str, points: f32, gap: f32) -> Self {
        let prop = |k: &str| css(style, k).or_else(|| css(base, k));
        let number = |s: &str| s.parse::<f32>().ok().filter(|n| n.is_finite());
        let space = |k: &str, lo: f32, hi: f32| {
            prop(k)
                .and_then(|s| {
                    if let Some(v) = s.strip_suffix("em") {
                        Some(number(v)? * points)
                    } else {
                        number(s.trim_end_matches("px"))
                    }
                })
                .unwrap_or(0.)
                .clamp(lo, hi)
        };
        let line = prop("line-height")
            .and_then(|s| {
                if let Some(v) = s.strip_suffix("px") {
                    Some(number(v)? / points)
                } else if let Some(v) = s.strip_suffix('%') {
                    Some(number(v)? / 100.)
                } else {
                    number(s.trim_end_matches("em"))
                }
            })
            .filter(|h| *h > 0.)
            .unwrap_or(1.2)
            .clamp(0.1, 5.);
        Self {
            letter: space("letter-spacing", -300., 100.),
            word: space("word-spacing", -100., 200.),
            line,
            gap,
            nowrap: prop("white-space") == Some("nowrap"),
        }
    }
    pub(super) fn scaled(&mut self, f: f32) {
        self.letter *= f;
        self.word *= f;
        self.gap *= f;
    }
    pub(super) fn apply(self, face: &mut ShapedLine, scale: f32) {
        if self.letter == 0. && self.word == 0. {
            return;
        }
        let mut runs = face.runs.clone();
        let mut offset = 0.;
        let mut last = None;
        let mut shift = 0.;
        for glyph in runs.iter_mut().flat_map(|run| &mut run.glyphs) {
            if last != Some(glyph.index) {
                last = Some(glyph.index);
                shift = offset;
                let space = face
                    .text
                    .get(glyph.index..)
                    .is_some_and(|s| s.starts_with(char::is_whitespace));
                offset += scale * (self.letter + if space { self.word } else { 0. });
            }
            glyph.position.x += px(shift);
        }
        // The original layout belongs to GPUI's shared font cache.
        **face = Arc::new(LineLayout {
            runs,
            width: (face.width + px(offset)).max(px(0.)),
            font_size: face.font_size,
            ascent: face.ascent,
            descent: face.descent,
            len: face.len(),
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn em_percentage_tracking_and_run_overrides() {
        let s = Spacing::read(
            "line-height:140%;letter-spacing:0.2em;",
            "word-spacing:4px;letter-spacing:1px;white-space:nowrap;",
            50.,
            8.,
        );
        assert_eq!(
            (s.letter, s.word, s.line, s.gap, s.nowrap),
            (10., 4., 1.4, 8., true)
        );
        let invalid = Spacing::read(
            "letter-spacing:NaN;word-spacing:-inf;line-height:bad;",
            "",
            22.,
            0.,
        );
        assert_eq!(invalid, Spacing::default());
        assert_eq!(Spacing::read("line-height:90px;", "", 60., 0.).line, 1.5);
    }
}
