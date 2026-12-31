//! Native FreeShow chart items. Parse on compilation, resolve cells on a
//! frozen live cue, and keep the original grid in the editable show.
use crate::{decoration::paint, show::string, widget::Widget};
use anyhow::{Result, bail, ensure};
use gpui::{Rgba, rgb};
use serde_json::{Value as V, json};
use std::sync::Arc;
mod render;
#[cfg(test)]
mod tests;
const COLORS: [u32; 8] = [
    0x3b82f6, 0x10b981, 0xf59e0b, 0xec4899, 0x8b5cf6, 0xf43f5e, 0x06b6d4, 0x14b8a6,
];
const STYLE: &str = "left:160px;top:90px;width:1600px;height:900px;color:#ffffff;";
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Bar,
    Line,
    Pie,
}
#[derive(Debug)]
pub(crate) struct Chart {
    kind: Kind,
    hole: f32,
    points: Arc<[Point]>,
    pub(crate) tokens: Option<Arc<str>>,
}
#[derive(Debug, Clone)]
struct Point {
    name: String,
    raw: String,
    value: f32,
    ink: Rgba,
}
type Grid = Vec<Vec<String>>;
fn rows(text: &str) -> Result<Grid> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && text.len() <= 65536,
        "Enter up to 64 KiB of chart data"
    );
    let mut rows = Grid::new();
    if text.starts_with('[') {
        let data: V = serde_json::from_str(text)?;
        let Some(grid) = data.as_array() else {
            bail!("Enter an array of chart rows")
        };
        for r in grid {
            let Some(cells) = r.as_array() else {
                bail!("Expected a row of chart values")
            };
            let mut row = vec![];
            for cell in cells {
                row.push(match cell {
                    V::String(s) => s.clone(),
                    V::Null => String::new(),
                    V::Number(n) => n.to_string(),
                    _ => bail!("Expected text or numbers in chart cells"),
                });
            }
            rows.push(row);
        }
    } else {
        for line in text.lines().filter(|s| !s.trim().is_empty()) {
            let row = if line.contains('\t') {
                line.split('\t').map(|s| s.trim().to_owned()).collect()
            } else {
                let Some((k, v)) = line.split_once(':') else {
                    bail!("Use Label: 30 or paste tab-separated rows")
                };
                vec![k.trim().to_owned(), v.trim().to_owned()]
            };
            rows.push(row);
        }
    }
    let count = rows.len() - usize::from(header(&rows));
    ensure!((1..=256).contains(&count), "Use 1 to 256 data rows");
    ensure!(
        rows.iter()
            .all(|r| r.len() <= 32 && r.iter().all(|s| s.len() <= 2048)),
        "Chart cell or row is too large"
    );
    Ok(rows)
}
fn header(grid: &Grid) -> bool {
    grid.first().is_some_and(|row| {
        row.first().is_some_and(|s| s == "Label") && row.get(1).is_none_or(|s| number(s).is_none())
    })
}
fn number(raw: &str) -> Option<f32> {
    raw.trim()
        .trim_end_matches('%')
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 1e25)
}
fn cell(r: &[String], i: usize) -> &str {
    r.get(i).map_or("", String::as_str)
}
pub(crate) fn edit_text(raw: &str) -> Result<String> {
    let grid = rows(raw)?;
    if grid
        .iter()
        .flatten()
        .any(|v| v.contains(['\n', '\r', '\t']) || v.trim() != v)
        || grid.iter().any(|r| r.len() < 2)
        || cell(&grid[0], 0).starts_with('[')
    {
        return Ok(raw.to_owned());
    }
    Ok(grid
        .iter()
        .map(|r| r.join("\t"))
        .collect::<Vec<_>>()
        .join("\n"))
}
pub(crate) fn write(
    items: &mut Vec<V>,
    index: Option<usize>,
    kind: &str,
    text: &str,
    hole: &str,
) -> Result<()> {
    let grid = rows(text)?;
    for (i, r) in grid.iter().enumerate().skip(usize::from(header(&grid))) {
        let v = cell(r, 1);
        ensure!(
            number(v).is_some() || (v.contains('{') && v.contains('}')),
            "Value on line {} should be a number or variable",
            i + 1
        );
    }
    let hole = number(hole)
        .filter(|v| (0.0..=100.0).contains(v))
        .ok_or_else(|| anyhow::anyhow!("Use a hole size from 0 to 100%"))?;
    let mut new_item = json!({"id":crate::show::id(),"type":"chart","style":STYLE,"chart":{}});
    let item = match index {
        Some(i) => items
            .get_mut(i)
            .filter(|v| v["type"] == "chart" && v["chart"].is_object() && v["locked"] != true)
            .ok_or_else(|| anyhow::anyhow!("Select an unlocked chart"))?,
        None => &mut new_item,
    };
    let data = serde_json::to_string(&grid)?;
    ensure!(data.len() <= 65536, "Reduce the chart data to 64 KiB");
    item["chart"]["type"] = json!(kind);
    item["chart"]["holeSize"] = json!(hole);
    item["chart"]["data"] = json!(data);
    if index.is_none() {
        items.push(new_item);
    }
    Ok(())
}
impl Chart {
    pub(crate) fn read(v: &V) -> Option<Self> {
        let d = &v["chart"];
        let raw = string(&d["data"]);
        let grid = rows(raw).ok()?;
        let kind = match string(&d["type"]) {
            "line" => Kind::Line,
            "pie" => Kind::Pie,
            _ => Kind::Bar,
        };
        let hole = (d["holeSize"].as_f64().unwrap_or(0.).clamp(0., 100.) / 100.) as f32;
        let points = grid
            .iter()
            .skip(usize::from(header(&grid)))
            .enumerate()
            .map(|(i, r)| Point {
                name: cell(r, 0).to_owned(),
                raw: cell(r, 1).to_owned(),
                value: number(cell(r, 1)).unwrap_or(0.),
                ink: paint(cell(r, 2)).unwrap_or_else(|| rgb(COLORS[i % 8])),
            })
            .collect();
        Some(Self {
            kind,
            hole,
            points,
            tokens: raw.contains('{').then(|| Arc::from(raw)),
        })
    }
    pub(crate) fn resolve(&self, mut f: impl FnMut(&str) -> String) -> Option<Arc<Widget>> {
        self.tokens.as_ref()?;
        let points = self
            .points
            .iter()
            .map(|p| {
                let raw = f(&p.raw);
                Point {
                    name: f(&p.name),
                    value: number(&raw).unwrap_or(0.),
                    raw,
                    ink: p.ink,
                }
            })
            .collect();
        Some(Arc::new(Widget::Chart(Self {
            kind: self.kind,
            hole: self.hole,
            points,
            tokens: None,
        })))
    }
}
