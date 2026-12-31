//! Convert cached chart values only. DrawingML references can name linked
//! spreadsheets or contain formulas. Never load or evaluate those sources.
use super::*;
use crate::show::{make_item, string};

const MAX_POINTS: usize = 256;
const MAX_SERIES: usize = 8;
const CELL: usize = 2048;
const DATA: usize = 65536;

struct Series {
    item: V,
    name: String,
    order: usize,
}

fn val<'a>(parent: Node<'a>, name: &str) -> Option<&'a str> {
    child(parent, name)?.attribute("val")
}

/// Cached labels are inert text. Avoid turning a foreign word in braces
/// into a FreeShow command or a substituted project field.
fn literal(text: &str) -> String {
    text.replace('{', "｛").replace('}', "｝")
}
fn caption(parent: Node<'_>) -> Result<String> {
    let Some(tx) = child(parent, "tx") else {
        return Ok(String::new());
    };
    let mut label = String::new();
    for n in tx
        .descendants()
        .filter(|n| n.has_tag_name("t") || n.has_tag_name("v"))
    {
        let value = n.text().unwrap_or("");
        ensure!(
            label.len() + value.len() <= CELL,
            "PowerPoint chart caption exceeds 2 KiB"
        );
        label.push_str(value);
    }
    Ok(literal(label.trim()))
}

struct Cache<'a> {
    values: Vec<Option<&'a str>>,
    percent: bool,
}

fn cache<'a>(data: Node<'a>) -> Result<Cache<'a>> {
    let source = child(data, "numLit")
        .or_else(|| child(data, "strLit"))
        .or_else(|| child(data, "numRef").and_then(|n| child(n, "numCache")))
        .or_else(|| child(data, "strRef").and_then(|n| child(n, "strCache")))
        .context("No supported cached data")?;
    let declared = val(source, "ptCount")
        .map(str::parse::<usize>)
        .transpose()?;
    ensure!(declared.is_none_or(|n| n <= MAX_POINTS), "Too many points");
    let mut size = 0;
    let mut values = Vec::new();
    for point in source.children().filter(|p| p.has_tag_name("pt")) {
        let idx = point
            .attribute("idx")
            .context("Missing point index")?
            .parse::<usize>()?;
        ensure!(
            idx < declared.unwrap_or(MAX_POINTS),
            "Chart point outside declared size"
        );
        let cell = child(point, "v")
            .context("Missing cached point")?
            .text()
            .unwrap_or("");
        size += cell.len();
        ensure!(cell.len() <= CELL && size <= DATA, "Chart cache too large");
        if values.len() <= idx {
            values.resize(idx + 1, None);
        }
        ensure!(values[idx].replace(cell).is_none(), "Duplicate chart point");
    }
    if let Some(n) = declared {
        values.resize(n, None);
    }
    let format = child(source, "formatCode")
        .and_then(|n| n.text())
        .unwrap_or("");
    let percent = format.trim_end().ends_with('%') && !format.contains(['"', '\\', ';']);
    Ok(Cache { values, percent })
}

fn ink(props: Node<'_>, palette: &Palette) -> Option<u32> {
    let paint = |p| child(p, "solidFill").and_then(|n| fill(n, palette));
    let style = child(props, "spPr")?;
    paint(style).or_else(|| child(style, "ln").and_then(paint))
}

fn series(
    node: Node<'_>,
    kind: &str,
    hole: usize,
    palette: &Palette,
    ordinal: usize,
) -> Result<Series> {
    let values = cache(child(node, "val").context("Missing values")?)?;
    ensure!(!values.values.is_empty(), "Empty chart cache");
    let labels = child(node, "cat").map(cache).transpose()?;
    ensure!(
        labels
            .as_ref()
            .is_none_or(|c| c.values.len() == values.values.len()),
        "Mismatched categories"
    );
    let mut colors = vec![ink(node, palette); values.values.len()];
    for point in node.children().filter(|n| n.has_tag_name("dPt")) {
        let idx = val(point, "idx")
            .context("Missing data point index")?
            .parse::<usize>()?;
        let slot = colors.get_mut(idx).context("Invalid data point index")?;
        if let Some(color) =
            ink(point, palette).or_else(|| child(point, "marker").and_then(|m| ink(m, palette)))
        {
            *slot = Some(color);
        }
    }
    let mut rows = Vec::new();
    for (idx, number) in values.values.iter().enumerate() {
        // An omitted value can be a gap in a series. Inventing a zero or
        // shifting neighbouring categories would change the chart's meaning.
        let raw = number.context("Missing numeric point")?.trim();
        let value = raw.parse::<f64>()?;
        ensure!(
            value.is_finite() && value.abs() <= 1e25 && (value == 0. || (value as f32) != 0.),
            "Invalid number"
        );
        let value = if values.percent {
            let scaled = (value * 100.).to_string();
            // Limit visible floating point noise from percent conversion.
            let readable = if scaled.len() > 14 && value.abs() >= 1e-9 {
                format!("{:.12}", value * 100.)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned()
            } else {
                scaled
            };
            format!("{readable}%")
        } else {
            value.to_string()
        };
        let label = if let Some(categories) = &labels {
            literal(categories.values[idx].unwrap_or(""))
        } else {
            (idx + 1).to_string()
        };
        let mut row = vec![label, value];
        if let Some(color) = colors[idx] {
            row.push(format!("#{color:08x}"));
        }
        rows.push(row);
    }
    let name = caption(node)?;
    let mut list = vec![];
    let data = serde_json::to_string(&rows)?;
    ensure!(
        data.len() <= DATA,
        "Chart series exceeds native editor limits"
    );
    crate::chart::write(&mut list, None, kind, &data, &hole.to_string())?;
    let mut item = list.pop().context("Missing chart")?;
    if !name.is_empty() {
        item["chart"]["seriesName"] = json!(name);
    }
    Ok(Series {
        item,
        name,
        order: val(node, "order")
            .and_then(|n| n.parse().ok())
            .unwrap_or(ordinal),
    })
}

fn title(text: &str, rect: Rect, color: u32) -> V {
    let mut t = make_item(text);
    t["style"] = json!(rect.css());
    let size = (rect.h * 0.67).clamp(12., 80.);
    t["lines"][0]["text"][0]["style"] = json!(format!(
        "font-size:{size:.1}px;font-weight:bold;color:#{color:06x};"
    ));
    t
}

fn layout(mut series: Vec<Series>, mut area: Rect, headline: &str, color: u32) -> Vec<V> {
    let count = series.len();
    if count == 0 {
        return vec![];
    }
    series.sort_by_key(|s| s.order);
    let mut items = Vec::new();
    if !headline.is_empty() {
        let h = area.h * 0.115;
        items.push(title(headline, Rect { h, ..area }, color));
        area.y += h;
        area.h -= h;
    }
    let columns = match count {
        1 => 1,
        2..=4 => 2,
        _ => 3,
    };
    let width = area.w / columns as f64;
    let height = area.h / count.div_ceil(columns) as f64;
    for (i, s) in series.into_iter().enumerate() {
        let mut rect = Rect {
            x: area.x + (i % columns) as f64 * width,
            y: area.y + (i / columns) as f64 * height,
            w: width,
            h: height,
        };
        if count > 1 {
            let name = if s.name.is_empty() {
                format!("Series {}", i + 1)
            } else {
                s.name
            };
            let h = rect.h * 0.14;
            items.push(title(&name, Rect { h, ..rect }, color));
            rect.h -= h;
            rect.y += h;
        }
        let mut item = s.item;
        item["style"] = json!(format!("{}color:#{color:06x};", rect.css()));
        items.push(item);
    }
    items
}

pub(super) fn read(
    package: &Package,
    path: &str,
    area: Rect,
    palette: &Palette,
    work: &mut Work,
) -> Result<Vec<V>> {
    let doc = package.xml(path)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("chartSpace"),
        "Invalid PowerPoint chart part"
    );
    let chart = child(root, "chart").context("Missing PowerPoint chart")?;
    let plot = child(chart, "plotArea").context("Missing PowerPoint plot")?;
    let mut result = vec![];
    let mut total = 0;
    for group in plot.children().filter(|n| n.is_element()) {
        let (kind, hole) = match group.tag_name().name() {
            "barChart" | "bar3DChart" => ("bar", 0),
            "lineChart" | "line3DChart" => ("line", 0),
            "pieChart" | "pie3DChart" => ("pie", 0),
            "doughnutChart" => (
                "pie",
                val(group, "holeSize")
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(50)
                    .clamp(10, 90),
            ),
            tag => {
                if tag.ends_with("Chart") {
                    work.warn("unsupported chart types");
                }
                continue;
            }
        };
        if group.tag_name().name().contains("3D")
            || val(group, "barDir") == Some("bar")
            || matches!(val(group, "grouping"), Some("stacked" | "percentStacked"))
        {
            work.warn("simplified chart layout");
        }
        for node in group.children().filter(|n| n.has_tag_name("ser")) {
            total += 1;
            if total > MAX_SERIES {
                work.warn("charts with more than eight series");
                return Ok(Vec::new());
            }
            work.spend(
                node.descendants()
                    .filter(|n| n.has_tag_name("pt") || n.has_tag_name("dPt"))
                    .count()
                    + 1,
            )?;
            match series(node, kind, hole, palette, result.len()) {
                Ok(series) => result.push(series),
                Err(_) => work.warn("missing, invalid or oversized chart series"),
            }
        }
    }
    if total == 0 {
        work.warn("unavailable chart data");
    }
    if result.len() > 1 {
        work.warn("series split into editable charts");
    }
    let headline = child(chart, "title")
        .map(caption)
        .transpose()?
        .unwrap_or_default();
    let background = child(root, "spPr")
        .and_then(|p| child(p, "solidFill"))
        .and_then(|n| fill(n, palette));
    let dark = background.is_some_and(|rgba| {
        let [r, g, b, a] = rgba.to_be_bytes().map(u32::from);
        a >= 128 && r * 299 + g * 587 + b * 114 < 128_000
    });
    let color = child(root, "txPr")
        .and_then(|p| desc(p, "solidFill"))
        .and_then(|f| fill(f, palette))
        .map_or(if dark { 0xffffff } else { 0x212529 }, |rgba| rgba >> 8);
    let mut items = layout(result, area, &headline, color);
    if let Some(ink) = background {
        for item in &mut items {
            item["style"] = json!(format!(
                "{}background-color:#{ink:08x};",
                string(&item["style"])
            ));
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
