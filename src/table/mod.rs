//! Native FreeShow table items. Parse presentation styles once when compiling a
//! show, and edit the original JSON so unknown per-cell metadata survives.
use crate::{
    col,
    decoration::paint,
    show::{Layer, css, string},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Div, FontWeight, Rgba, SharedString, TextAlign, div, prelude::*, px, rgb, rgba};
use serde_json::{Value as V, json};
mod edit;
mod import;
pub(crate) use edit::{Action, Draft};
pub(crate) use import::{delimited, powerpoint};
#[cfg(test)]
mod tests;

const MAX_ROWS: usize = 128;
const MAX_COLS: usize = 48;
const MAX_CELLS: usize = 1024;
const MAX_TEXT: usize = 16_384;
const HEADER: &str = "font-weight:bold;background-color:rgba(255,255,255,0.05);";
const STYLE: &str = "left:100px;top:130px;width:1720px;height:820px;font-size:46px;color:#ffffff;";
const ALIGN: &str = "align-items:center;text-align:center;";

pub(crate) fn is_layer(layer: &Layer) -> bool {
    matches!(
        layer.widget.as_deref(),
        Some(crate::widget::Widget::Table(_))
    )
}
pub(crate) fn plain(layer: &Layer) -> Option<&str> {
    if let Some(crate::widget::Widget::Table(t)) = layer.widget.as_deref() {
        Some(&t.plain)
    } else if layer.editable && layer.image.is_none() {
        Some(&layer.text)
    } else {
        None
    }
}

fn cell(text: &str, style: &str) -> V {
    if style.is_empty() {
        json!({"text":text})
    } else {
        json!({"text":text,"style":style})
    }
}
fn item(rows: Vec<V>) -> V {
    json!({"type":"table","id":crate::show::id(),"textFit":"none","style":STYLE,"align":ALIGN,
        "table":{"borderColor":"rgba(255,255,255,0.2)","borderWidth":1,"rows":rows}})
}
fn blank() -> V {
    item(
        (0..3)
            .map(|r| json!({"cells":vec![cell("",if r==0{HEADER}else{""});3]}))
            .collect(),
    )
}

fn dimensions(data: &V) -> Result<(usize, usize)> {
    let rows = data["rows"].as_array().context("Missing table rows")?;
    ensure!(
        (1..=MAX_ROWS).contains(&rows.len()),
        "Use 1 to {MAX_ROWS} table rows"
    );
    let mut cols = 0;
    let mut size = 0;
    for row in rows {
        let cells = row["cells"].as_array().context("Missing table cells")?;
        cols = cols.max(cells.len());
        ensure!(
            cols <= MAX_COLS && cols * rows.len() <= MAX_CELLS,
            "Use at most {MAX_COLS} columns and {MAX_CELLS} cells"
        );
        for c in cells {
            ensure!(
                c.is_object() && (c["text"].is_null() || c["text"].is_string()),
                "Invalid table cell"
            );
            let len = string(&c["text"]).len();
            ensure!(
                len <= MAX_TEXT,
                "A table cell can contain up to 16 KiB of text"
            );
            size += len + string(&c["style"]).len();
            ensure!(size <= 1_048_576, "Table text and formatting exceed 1 MiB");
        }
    }
    ensure!(cols > 0, "A table needs at least one column");
    Ok((rows.len(), cols))
}
pub(crate) fn validate(source: &V) -> Result<()> {
    if source["type"] == "table" && !source["table"].is_null() {
        dimensions(&source["table"])?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct Cell {
    text: SharedString,
    fg: Rgba,
    bg: Option<Rgba>,
    font: Option<SharedString>,
    points: f32,
    weight: f32,
    italic: bool,
    underline: bool,
    strike: bool,
    align: TextAlign,
    vertical: &'static str,
}
impl Cell {
    fn read(v: &V, base: &str, align: &str, heading: bool) -> Self {
        let style = string(&v["style"]);
        let get = |key: &str| css(style, key).or_else(|| css(base, key));
        let weight = match get("font-weight") {
            Some("bold" | "bolder") => 700.,
            Some(s) => s.parse::<u16>().unwrap_or(400).clamp(100, 900) as f32,
            None if heading => 700.,
            _ => 400.,
        };
        let decoration = get("text-decoration")
            .or_else(|| get("text-decoration-line"))
            .unwrap_or("");
        let bg = css(style, "background-color")
            .or_else(|| css(style, "background"))
            .and_then(paint)
            .or_else(|| heading.then(|| rgba(0xffffff0d)));
        let points = get("font-size")
            .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(46.)
            .clamp(6., 300.);
        let vertical = match css(style, "vertical-align")
            .or_else(|| css(style, "align-items"))
            .or_else(|| css(align, "align-items"))
        {
            Some("flex-start" | "top" | "start") => "top",
            Some("flex-end" | "end" | "bottom") => "bottom",
            _ => "center",
        };
        let horizontal = match css(style, "text-align")
            .or_else(|| css(align, "text-align"))
            .or_else(|| css(base, "text-align"))
        {
            Some("left" | "start") => TextAlign::Left,
            Some("right" | "end") => TextAlign::Right,
            _ => TextAlign::Center,
        };
        Self {
            text: SharedString::new(string(&v["text"])),
            fg: get("color").and_then(paint).unwrap_or(rgb(0xffffff)),
            bg,
            points,
            weight,
            font: get("font-family")
                .and_then(|f| f.split(',').next())
                .map(|f| f.trim().trim_matches(['\'', '"']))
                .filter(|s| !s.is_empty() && s.len() <= 256)
                .map(SharedString::new),
            italic: matches!(get("font-style"), Some("italic" | "oblique")),
            underline: decoration.contains("underline"),
            strike: decoration.contains("line-through"),
            align: horizontal,
            vertical,
        }
    }
    fn render(&self, rect: [f32; 4], scale: f32) -> Div {
        let [x, y, w, h] = rect;
        let size = (self.points * scale).min(h / 1.15).max(0.25);
        let mut container = col()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .px(px((12. * scale).min(w * 0.15)))
            .py(px((8. * scale).min(h * 0.10)));
        if let Some(bg) = self.bg {
            container = container.bg(bg);
        }
        if self.text.is_empty() {
            return container;
        }
        let label = div()
            .w_full()
            .text_size(px(size))
            .line_height(px(size * 1.14))
            .text_color(self.fg)
            .font_weight(FontWeight(self.weight))
            .text_align(self.align)
            .when_some(self.font.clone(), |d, f| d.font_family(f))
            .when(self.italic, |d| d.italic())
            .when(self.underline, |d| d.underline())
            .when(self.strike, |d| d.line_through())
            .child(self.text.clone());
        match self.vertical {
            "top" => container.justify_start(),
            "bottom" => container.justify_end(),
            _ => container.justify_center(),
        }
        .child(label)
    }
}

// Prefix sums keep adjacent edges coincident even for fractional design
// pixels, and preserve imported PowerPoint row and column proportions.
fn axis(values: &V, n: usize) -> Vec<f32> {
    let valid = values.as_array().filter(|v| {
        v.len() == n
            && v.iter()
                .all(|x| x.as_f64().is_some_and(|v| (0.00001..=1e10).contains(&v)))
    });
    let mut offsets = Vec::with_capacity(n + 1);
    let mut total = 0.;
    offsets.push(0.);
    for i in 0..n {
        total += valid.and_then(|v| v[i].as_f64()).unwrap_or(1.);
        offsets.push(total);
    }
    offsets.into_iter().map(|x| (x / total) as f32).collect()
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    x: Vec<f32>,
    y: Vec<f32>,
    cells: Vec<Cell>,
    plain: String,
    border: Rgba,
    width: f32,
}
impl Table {
    pub(crate) fn read(source: &V) -> Result<Self> {
        let default;
        let data = if source["table"].is_null() {
            default = blank();
            &default["table"]
        } else {
            &source["table"]
        };
        let (rows, cols) = dimensions(data)?;
        let mut cells = Vec::with_capacity(rows * cols);
        let mut plain = String::new();
        for r in 0..rows {
            for c in 0..cols {
                let v = &data["rows"][r]["cells"][c];
                if c != 0 {
                    plain.push('\t');
                } else if r != 0 {
                    plain.push('\n');
                }
                plain.push_str(string(&v["text"]));
                cells.push(Cell::read(
                    v,
                    string(&source["style"]),
                    string(&source["align"]),
                    r == 0 && data["headers"] == true,
                ));
            }
        }
        Ok(Self {
            x: axis(&data["colWidths"], cols),
            y: axis(&data["rowHeights"], rows),
            cells,
            plain,
            border: paint(string(&data["borderColor"])).unwrap_or(rgba(0xffffff33)),
            width: data["borderWidth"].as_f64().unwrap_or(1.).clamp(0., 32.) as f32,
        })
    }
    pub(crate) fn render(&self, layer: &Layer, mut container: Div, width: f32) -> Div {
        let scale = width / 1920.;
        let (w, h) = (layer.bounds[2] * scale, layer.bounds[3] * scale);
        let cols = self.x.len() - 1;
        for (i, cell) in self.cells.iter().enumerate() {
            let (r, c) = (i / cols, i % cols);
            let (x, y) = (w * self.x[c], h * self.y[r]);
            container = container.child(cell.render(
                [
                    x,
                    y,
                    (w * self.x[c + 1] - x).max(0.),
                    (h * self.y[r + 1] - y).max(0.),
                ],
                scale,
            ));
        }
        if self.width > 0. {
            let line = (self.width * scale).max(0.5).min(w.min(h));
            for &p in &self.x {
                container = container.child(
                    div()
                        .absolute()
                        .left(px((w * p - line / 2.).clamp(0., (w - line).max(0.))))
                        .top_0()
                        .w(px(line))
                        .h_full()
                        .bg(self.border),
                );
            }
            for &p in &self.y {
                container = container.child(
                    div()
                        .absolute()
                        .top(px((h * p - line / 2.).clamp(0., (h - line).max(0.))))
                        .left_0()
                        .h(px(line))
                        .w_full()
                        .bg(self.border),
                );
            }
        }
        container
    }
}
