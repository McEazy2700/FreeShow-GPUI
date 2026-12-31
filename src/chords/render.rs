use super::notation::{Mark, Sheet, offsets, transpose};
use crate::{Cue, Layer};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub enabled: bool,
    pub color: u32,
    pub size: u16,
    pub shift: i8,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            enabled: false,
            color: 0xff851b,
            size: 60,
            shift: 0,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Setting {
    Show,
    Size(i16),
    Color,
    Shift(i8),
}
pub const COLORS: [u32; 6] = [0xff851b, 0xffdc88, 0x70e6a0, 0x6abfff, 0xf35cad, 0xffffff];
impl Style {
    pub fn read(item: &V) -> Self {
        let data = &item["chords"];
        let mut style = Self::default();
        style.enabled = data == true || data["enabled"] == true;
        style.color = crate::show::color(data["color"].as_str().unwrap_or(""), style.color);
        style.size = data["size"].as_u64().unwrap_or(60).clamp(20, 180) as u16;
        style.shift = data["transpose"].as_i64().unwrap_or(0).clamp(-12, 12) as i8;
        style
    }
    pub fn write(self) -> V {
        json!({"enabled":self.enabled,"color":format!("#{:06x}",self.color),"size":self.size,"transpose":self.shift})
    }
    pub fn change(&mut self, s: Setting) {
        match s {
            Setting::Show => self.enabled ^= true,
            Setting::Size(v) => self.size = self.size.saturating_add_signed(v).clamp(20, 180),
            Setting::Shift(v) => self.shift = self.shift.saturating_add(v).clamp(-12, 12),
            Setting::Color => {
                let i = COLORS
                    .iter()
                    .position(|c| *c == self.color)
                    .unwrap_or(COLORS.len() - 1);
                self.color = COLORS[(i + 1) % COLORS.len()];
            }
        }
    }
}
pub struct Frame<'a> {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub color: u32,
    pub bold: bool,
    pub align: &'a str,
    pub style: Style,
}
struct Measured {
    width: f32,
    height: f32,
    text: String,
    chords: Vec<(f32, String)>,
}
fn measure(text: &str, size: f32, bold: bool, fonts: &WindowTextSystem) -> ShapedLine {
    let mut f = font(".SystemUIFont");
    if bold {
        f.weight = FontWeight::BOLD;
    }
    let run = TextRun {
        len: text.len(),
        font: f,
        color: rgb(0xffffff).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    fonts.shape_line(text.to_owned().into(), px(size), &[run], None)
}
fn label(text: String, size: f32, color: u32, bold: bool) -> Div {
    div()
        .absolute()
        .whitespace_nowrap()
        .font_family(".SystemUIFont")
        .font_weight(if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        })
        .line_height(px(size * 1.2))
        .text_size(px(size))
        .text_color(rgb(color))
        .child(text)
}
impl Frame<'_> {
    pub fn cue(&self, cue: &Cue, fonts: &WindowTextSystem) -> Option<Div> {
        if !self.style.enabled || !cue.layers.iter().any(|l| l.chords.is_some()) {
            return None;
        }
        let mut rows = vec![];
        for layer in cue
            .layers
            .iter()
            .filter(|l| l.editable && l.image.is_none())
        {
            for (n, text) in layer.text.split('\n').enumerate() {
                rows.push((text, layer.chords.as_ref().map_or(&[][..], |s| s.marks(n))));
            }
        }
        if !rows.iter().any(|(_, r)| !r.is_empty()) {
            return None;
        }
        Some(self.draw(&rows, fonts))
    }
    pub fn preview(&self, text: &str, sheet: &Sheet, fonts: &WindowTextSystem) -> Div {
        let rows = text
            .split('\n')
            .enumerate()
            .map(|(n, t)| (t, sheet.marks(n)))
            .collect::<Vec<_>>();
        self.draw(&rows, fonts)
    }
    // Shape the original lyric as a single line. Position symbols against
    // actual glyph boundaries, including proportional fonts and ligatures.
    fn draw(&self, rows: &[(&str, &[Mark])], fonts: &WindowTextSystem) -> Div {
        let unit = 100.;
        let chord_size = f32::from(self.style.size.clamp(20, 180));
        let mut widest = 1f32;
        let mut total = 0f32;
        let mut measured = Vec::with_capacity(rows.len().min(512));
        for &(text, marks) in rows.iter().take(512) {
            let lyric = measure(
                if text.is_empty() { " " } else { text },
                unit,
                self.bold,
                fonts,
            );
            let mut right = 0f32;
            let mut chords = vec![];
            let units = text.encode_utf16().count();
            for (byte, m) in offsets(text, marks).take(512) {
                let symbol = transpose(&m.key, self.style.shift);
                if symbol.is_empty() || symbol.contains(['\n', '\r']) {
                    continue;
                }
                let anchor = if text.is_empty() {
                    0.
                } else {
                    f32::from(lyric.x_for_index(byte))
                };
                let excess = m.pos.saturating_sub(units).min(96) as f32;
                let x = (anchor + excess * chord_size * 0.6).max(right);
                right = x
                    + f32::from(measure(&symbol, chord_size, true, fonts).width)
                    + chord_size * 0.28;
                chords.push((x, symbol));
            }
            let width = right.max(f32::from(lyric.width));
            let mut height = if chords.is_empty() {
                0.
            } else {
                chord_size * 1.23
            };
            if !text.trim().is_empty() || chords.is_empty() {
                height += unit * 1.21;
            }
            total += height;
            widest = widest.max(width);
            measured.push(Measured {
                width,
                height,
                text: text.to_owned(),
                chords,
            });
        }
        let factor = (self.font_size / unit)
            .min(self.width * 0.96 / widest)
            .min(self.height * 0.98 / total.max(1.))
            .max(0.0001);
        let mut frame = div()
            .relative()
            .overflow_hidden()
            .flex_none()
            .w(px(self.width))
            .h(px(self.height));
        let mut y = ((self.height - total * factor) * 0.5).max(0.);
        for row in measured {
            let free = (self.width - row.width * factor).max(0.);
            let x = match self.align {
                "left" => 0.,
                "right" => free,
                _ => free * 0.5,
            };
            let lyric_y = if row.chords.is_empty() {
                y
            } else {
                y + chord_size * 1.23 * factor
            };
            for (dx, symbol) in row.chords {
                frame = frame.child(
                    label(symbol, chord_size * factor, self.style.color, true)
                        .left(px(x + dx * factor))
                        .top(px(y)),
                );
            }
            if !row.text.is_empty() {
                frame = frame.child(
                    label(row.text, unit * factor, self.color, self.bold)
                        .left(px(x))
                        .top(px(lyric_y)),
                );
            }
            y += row.height * factor;
        }
        frame
    }
}
pub fn standard(cue: Option<&Cue>, l: &Layer, w: f32, fonts: &WindowTextSystem) -> Option<Div> {
    let cue = cue?;
    let scale = w / 1920.;
    let group = l.text.strip_suffix(cue.text.as_ref()).unwrap_or("").trim();
    let header = if group.is_empty() { 0. } else { 46. * scale };
    let body = Frame {
        width: l.bounds[2] * scale,
        height: (l.bounds[3] * scale - header).max(1.),
        font_size: l.size * scale,
        color: l.fg,
        bold: l.bold,
        align: &l.align,
        style: Style {
            enabled: true,
            ..Default::default()
        },
    }
    .cue(cue, fonts)?;
    if group.is_empty() {
        return Some(body);
    }
    Some(
        crate::col()
            .flex_none()
            .child(
                div()
                    .h(px(header))
                    .text_size(px(header * 0.8))
                    .line_height(px(header))
                    .text_color(rgb(l.fg))
                    .truncate()
                    .child(group.to_owned()),
            )
            .child(body),
    )
}
