//! Small native slide items. QR modules are generated locally, never by
//! requesting a remote image or opening the encoded URL.
use crate::{
    decoration::paint,
    show::{Layer, string},
};
use chrono::{DateTime, Local, Timelike};
use gpui::{Bounds, Div, PathBuilder, Rgba, canvas, fill, point, prelude::*, px, rgb, size};
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::Value;
use std::{f32::consts::TAU, sync::Arc};

#[derive(Debug)]
pub enum Widget {
    Icon(crate::symbols::Symbol),
    Visualizer(crate::visualizer::Visual),
    Captions(crate::captions::Caption),
    Chart(crate::chart::Chart),
    Indicator(crate::indicators::Indicator),
    Metronome,
    Weather(crate::weather::Weather),
    Table(crate::table::Table),
    Code {
        size: u16,
        spans: Vec<(u16, u16, u16)>,
        fg: Rgba,
        bg: Rgba,
    },
    Hands(bool),
    Clock(String, i64, Option<bool>),
}
impl Widget {
    pub fn read(v: &Value) -> Option<Arc<Self>> {
        match string(&v["type"]) {
            "timer" | "slide_tracker" | "events" => crate::indicators::Indicator::read(v)
                .map(Self::Indicator)
                .map(Arc::new),
            "captions" => Some(Arc::new(Self::Captions(crate::captions::Caption::read(v)))),
            "visualizer" => Some(Arc::new(Self::Visualizer(crate::visualizer::Visual::read(
                v,
            )))),
            "icon" => crate::symbols::Symbol::read(v)
                .map(Self::Icon)
                .map(Arc::new),
            "metronome" => Some(Arc::new(Self::Metronome)),
            "weather" => Some(Arc::new(Self::Weather(crate::weather::Weather::read(v)))),
            "chart" => crate::chart::Chart::read(v).map(Self::Chart).map(Arc::new),
            "table" => crate::table::Table::read(v)
                .ok()
                .map(Self::Table)
                .map(Arc::new),
            "qr_code" => {
                let data = &v["qr_code"];
                let text = string(&data["text"]);
                if text.is_empty() || text.len() > 2953 {
                    return None;
                }
                let code = QrCode::encode_text(text, QrCodeEcc::Medium)
                    .or_else(|_| QrCode::encode_text(text, QrCodeEcc::Low))
                    .ok()?;
                let mut spans = vec![];
                let size = code.size();
                for y in 0..size {
                    let mut x = 0;
                    while x < size {
                        if !code.get_module(x, y) {
                            x += 1;
                            continue;
                        }
                        let start = x;
                        while x < size && code.get_module(x, y) {
                            x += 1;
                        }
                        spans.push(((start + 4) as u16, (x + 4) as u16, (y + 4) as u16));
                    }
                }
                Some(Arc::new(Self::Code {
                    size: (size + 8) as u16,
                    spans,
                    fg: paint(string(&data["color"])).unwrap_or(rgb(0)),
                    bg: paint(string(&data["background"])).unwrap_or(rgb(0xffffff)),
                }))
            }
            "clock" => {
                let clock = &v["clock"];
                let seconds = clock["seconds"] == true;
                let mut automatic = None;
                let fmt = match string(&clock["type"]) {
                    "analog" => return Some(Arc::new(Self::Hands(seconds))),
                    "custom" => format_tokens(string(&clock["customFormat"])),
                    _ => {
                        let mut fmt = match string(&clock["dateFormat"]) {
                            "none" | "" => String::new(),
                            other => format_tokens(other),
                        };
                        if fmt.is_empty() || clock["showTime"] != false {
                            if !fmt.is_empty() {
                                fmt.push(' ');
                            }
                            let time = &clock["timeFormat"];
                            match time.as_u64().or_else(|| string(time).parse().ok()) {
                                Some(12) => {
                                    fmt.push_str(if seconds { "%-I:%M:%S %p" } else { "%-I:%M %p" })
                                }
                                Some(24) => {
                                    fmt.push_str(if seconds { "%H:%M:%S" } else { "%H:%M" })
                                }
                                _ => automatic = Some(seconds),
                            }
                        }
                        fmt
                    }
                };
                Some(Arc::new(Self::Clock(
                    fmt,
                    clock["offsetDays"]
                        .as_i64()
                        .unwrap_or(0)
                        .clamp(-10000, 10000),
                    automatic,
                )))
            }
            _ => None,
        }
    }
    pub fn ticking(&self) -> bool {
        if let Self::Indicator(v) = self {
            return v.ticks();
        }
        !matches!(
            self,
            Self::Code { .. }
                | Self::Table(_)
                | Self::Chart(_)
                | Self::Metronome
                | Self::Weather(_)
                | Self::Icon(_)
                | Self::Visualizer(_)
                | Self::Captions(_)
        )
    }
    pub fn render(self: &Arc<Self>, layer: &Layer, box_view: Div, width: f32) -> Div {
        if let Self::Weather(data) = self.as_ref() {
            return data.render(layer, box_view, width);
        }
        if let Self::Metronome = self.as_ref() {
            return crate::metronome::render(box_view, layer.fg);
        }
        if let Self::Indicator(indicator) = self.as_ref() {
            return indicator.render(layer, box_view, width);
        }
        if let Self::Captions(caption) = self.as_ref() {
            return caption.render(layer, box_view, width);
        }
        if let Self::Visualizer(visual) = self.as_ref() {
            return visual.render(box_view);
        }
        if let Self::Icon(icon) = self.as_ref() {
            return icon.render(layer, box_view, width);
        }
        if let Self::Chart(chart) = self.as_ref() {
            return chart.render(layer, box_view, width);
        }
        if let Self::Table(table) = self.as_ref() {
            return table.render(layer, box_view, width);
        }
        let now = Local::now();
        if let Self::Clock(fmt, days, automatic) = self.as_ref() {
            let mut text = label(fmt, *days, now);
            if let Some(seconds) = automatic {
                text.push_str(
                    &now.format(crate::welcome::clock::pattern(*seconds))
                        .to_string(),
                );
            }
            let length = text.chars().count().max(1) as f32;
            let font = layer
                .size
                .min(layer.bounds[2] / (length * 0.67))
                .min(layer.bounds[3] / 1.25)
                * width
                / 1920.;
            return box_view
                .justify_center()
                .items_center()
                .text_color(rgb(layer.fg))
                .text_size(px(font))
                .line_height(px(font * 1.14))
                .child(text);
        }
        let this = self.clone();
        let ink = rgb(layer.fg);
        box_view.child(
            canvas(
                |_, _, _| (),
                move |b, _, win, _| {
                    let side = f32::from(b.size.width.min(b.size.height));
                    if side < 1. {
                        return;
                    }
                    let center = b.center();
                    match this.as_ref() {
                        Self::Code {
                            size: n,
                            spans,
                            fg,
                            bg,
                        } => {
                            let step = side / (*n as f32);
                            let edge = |v: u16| px((v as f32 * step).round());
                            let origin = center - point(px(side * 0.5), px(side * 0.5));
                            win.paint_quad(fill(
                                Bounds::new(origin, size(px(side), px(side))),
                                *bg,
                            ));
                            for &(x, right, y) in spans {
                                let from = origin + point(edge(x), edge(y));
                                let to = origin + point(edge(right), edge(y + 1));
                                win.paint_quad(fill(Bounds::from_corners(from, to), *fg));
                            }
                        }
                        Self::Hands(seconds) => {
                            let radius = side * 0.48;
                            let pos = |angle: f32, len: f32| {
                                center
                                    + point(
                                        px(angle.sin() * radius * len),
                                        px(-angle.cos() * radius * len),
                                    )
                            };
                            let mut ticks = PathBuilder::stroke(px(side * 0.009));
                            for i in 0..60 {
                                let a = i as f32 * TAU / 60.;
                                ticks.move_to(pos(a, if i % 5 == 0 { 0.84 } else { 0.95 }));
                                ticks.line_to(pos(a, 1.));
                            }
                            if let Ok(p) = ticks.build() {
                                win.paint_path(p, ink);
                            }
                            let h = (now.hour() % 12) as f32 + now.minute() as f32 / 60.;
                            let m = now.minute() as f32 + now.second() as f32 / 60.;
                            for (phase, len, stroke, color) in [
                                (h / 12., 0.55, 0.035, ink),
                                (m / 60., 0.78, 0.024, ink),
                                (now.second() as f32 / 60., 0.86, 0.009, rgb(0xff4466)),
                            ]
                            .into_iter()
                            .take(if *seconds { 3 } else { 2 })
                            {
                                let mut hand = PathBuilder::stroke(px(side * stroke));
                                hand.move_to(center);
                                hand.line_to(pos(phase * TAU, len));
                                if let Ok(p) = hand.build() {
                                    win.paint_path(p, color);
                                }
                            }
                        }
                        _ => {}
                    }
                },
            )
            .size_full(),
        )
    }
}
fn label(format: &str, days: i64, now: DateTime<Local>) -> String {
    (now + chrono::Duration::days(days))
        .format(format)
        .to_string()
}
fn format_tokens(raw: &str) -> String {
    const TOKENS: &[(&str, &str)] = &[
        ("YYYY", "%Y"),
        ("YY", "%y"),
        ("MMMM", "%B"),
        ("MMM", "%b"),
        ("MM", "%m"),
        ("M", "%-m"),
        ("DD", "%d"),
        ("D", "%-d"),
        ("dddd", "%A"),
        ("ddd", "%a"),
        ("HH", "%H"),
        ("H", "%-H"),
        ("hh", "%I"),
        ("h", "%-I"),
        ("mm", "%M"),
        ("ss", "%S"),
        ("A", "%p"),
        ("a", "%P"),
    ];
    let mut s = raw.trim();
    if s.is_empty() || s.len() > 180 {
        return "%H:%M".into();
    }
    let mut output = String::new();
    while !s.is_empty() {
        if let Some(rest) = s.strip_prefix('[')
            && let Some((literal, left)) = rest.split_once(']')
        {
            output.push_str(&literal.replace('%', "%%"));
            s = left;
        } else if let Some((token, value)) = TOKENS.iter().find(|(key, _)| s.starts_with(key)) {
            output.push_str(value);
            s = &s[token.len()..];
        } else {
            let c = s.chars().next().unwrap();
            if c == '%' {
                output.push('%');
            }
            output.push(c);
            s = &s[c.len_utf8()..];
        }
    }
    output
}
#[cfg(test)]
mod tests {
    use super::{Local, Widget, format_tokens, label};
    use chrono::TimeZone;
    use serde_json::json;
    #[test]
    fn custom_clock_literals_and_date_offset() {
        let now = Local.with_ymd_and_hms(2024, 2, 28, 14, 10, 5).unwrap();
        assert_eq!(
            label(&format_tokens("YYYY-MM-DD [at] hh:mm:ss A [%]"), 1, now),
            "2024-02-29 at 02:10:05 PM %"
        );
    }
    #[test]
    fn qr_quiet_zone_covers_all_spans() {
        let item = Widget::read(&json!({"type":"qr_code","qr_code":{"text":"Rehearsal"}})).unwrap();
        let Widget::Code { size, spans, .. } = item.as_ref() else {
            panic!()
        };
        assert!(
            spans
                .iter()
                .all(|(x, r, y)| *x >= 4 && *r <= size - 4 && *y >= 4 && *y < size - 4)
        );
        assert_eq!(spans[0], (4, 11, 4));
    }
}
