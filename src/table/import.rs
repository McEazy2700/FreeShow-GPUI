use super::{HEADER, MAX_CELLS, MAX_COLS, MAX_ROWS, MAX_TEXT, cell, dimensions, item};
use crate::show::{Show, id};
use anyhow::{Result, ensure};
use roxmltree::Node;
use serde_json::{Value as V, json};

// RFC 4180 fields, including escaped quotes, trailing empty cells, multiline
// records and the tab-delimited text copied out of spreadsheet applications.
pub(super) fn rows(input: &str, delimiter: char) -> Result<Vec<Vec<String>>> {
    ensure!(
        input.len() <= 4 * 1024 * 1024,
        "Spreadsheet text exceeds 4 MiB"
    );
    let mut rows = vec![];
    let mut fields = Vec::new();
    let mut text = String::new();
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    let mut ended = false;
    while let Some(ch) = chars.next() {
        if quoted {
            match ch {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    text.push('"');
                }
                '"' => {
                    quoted = false;
                    ended = true;
                }
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    text.push('\n');
                }
                _ => text.push(ch),
            }
        } else if ch == delimiter || matches!(ch, '\r' | '\n') {
            fields.push(std::mem::take(&mut text));
            ended = false;
            ensure!(fields.len() <= MAX_COLS, "Too many table columns");
            if ch != delimiter {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                rows.push(std::mem::take(&mut fields));
                ensure!(rows.len() <= 4096, "Import up to 4,096 rows at once");
            }
        } else if ch == '"' && text.is_empty() && !ended {
            quoted = true;
        } else {
            ensure!(!ended, "Unexpected content after a quoted cell");
            text.push(ch);
        }
        ensure!(text.len() <= MAX_TEXT, "A table cell exceeds 16 KiB");
    }
    ensure!(!quoted, "Unclosed quoted cell");
    if ended || !fields.is_empty() || !text.is_empty() {
        fields.push(text);
        ensure!(fields.len() <= MAX_COLS, "Too many table columns");
        rows.push(fields);
    }
    ensure!(
        !rows.is_empty() && rows.len() <= 4096,
        "Expected 1 to 4,096 rows"
    );
    Ok(rows)
}

pub(crate) fn delimited(name: &str, input: &str, delimiter: char) -> Result<Show> {
    let records = rows(input, delimiter)?;
    let cols = records.iter().map(Vec::len).max().unwrap_or(0);
    ensure!(cols > 0, "No table columns");
    let header_bytes = records[0].iter().map(String::len).sum::<usize>();
    ensure!(
        header_bytes * records.len().div_ceil(11) <= 16 * 1024 * 1024,
        "Repeated table headers would exceed 16 MiB"
    );
    let make_row = |row: &[String], heading: bool| {
        let style = if heading { HEADER } else { "" };
        let cells = (0..cols)
            .map(|c| cell(row.get(c).map_or("", String::as_str), style))
            .collect::<Vec<_>>();
        json!({"cells":cells})
    };
    // Twelve rows fit in the default 16:9 box. Repeat the first row as a
    // heading on every continuation slide so the columns remain legible.
    let heading = make_row(&records[0], true);
    let mut show = Show::new(name, &[]);
    show.data["slides"] = json!({});
    show.data["origin"] = json!("table");
    show.order().clear();
    let mut first = 1;
    loop {
        let last = (first + 11).min(records.len());
        let mut page = vec![heading.clone()];
        page.extend(records[first..last].iter().map(|r| make_row(r, false)));
        let mut table = item(page);
        table["table"]["headers"] = json!(true);
        dimensions(&table["table"])?;
        let key = id();
        let label = if records.len() <= 12 {
            "Table".into()
        } else {
            format!("Rows {}–{}", first + 1, last)
        };
        show.data["slides"][&key] = json!({"group":label,"notes":"","settings":{},"items":[table]});
        show.order().push(json!({"id":key}));
        if last == records.len() {
            break;
        }
        first = last;
    }
    show.compile()?;
    Ok(show)
}

fn child<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|v| v.has_tag_name(name))
}
fn weight(n: Node<'_, '_>, key: &str) -> f64 {
    n.attribute(key)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|x| (1.0..=1e10).contains(x))
        .unwrap_or(1.)
}

// DrawingML tables stay editable. Use the leading run's style for a cell
// because FreeShow represents each cell by one text and one style string.
pub(crate) fn powerpoint<'a>(
    table: Node<'a, 'a>,
    bounds: String,
    scale: f64,
    color: impl Fn(Node<'a, 'a>) -> Option<u32>,
) -> Result<(V, usize, bool)> {
    let mut imported = vec![];
    let mut heights = vec![];
    let mut merged = false;
    let mut count = 0;
    let mut border = None;
    let widths = child(table, "tblGrid").map_or_else(Vec::new, |grid| {
        grid.children()
            .filter(|n| n.has_tag_name("gridCol"))
            .map(|n| weight(n, "w"))
            .collect()
    });
    let header = child(table, "tblPr")
        .and_then(|n| n.attribute("firstRow"))
        .is_some_and(|v| matches!(v, "1" | "true"));
    for r in table.children().filter(|n| n.has_tag_name("tr")) {
        ensure!(
            imported.len() < MAX_ROWS,
            "PowerPoint table has too many rows"
        );
        heights.push(weight(r, "h"));
        let mut cells = vec![];
        for c in r.children().filter(|v| v.has_tag_name("tc")) {
            count += 1;
            ensure!(
                count <= MAX_CELLS && cells.len() < MAX_COLS,
                "PowerPoint table is too large"
            );
            if ["rowSpan", "gridSpan", "vMerge", "hMerge"]
                .iter()
                .any(|&k| c.attribute(k).is_some())
            {
                merged = true;
            }
            let mut style = String::new();
            if let Some(props) = child(c, "tcPr") {
                if let Some(bg) = child(props, "solidFill").and_then(&color) {
                    style.push_str(&format!("background-color:#{bg:08x};"));
                }
                if let Some(v) = props.attribute("anchor") {
                    style.push_str(match v {
                        "t" => "vertical-align:top;",
                        "b" => "vertical-align:bottom;",
                        _ => "vertical-align:middle;",
                    });
                }
                if border.is_none() {
                    border = props
                        .children()
                        .find(|n| matches!(n.tag_name().name(), "lnL" | "lnR" | "lnB" | "lnT"))
                        .and_then(|n| {
                            child(n, "solidFill")
                                .and_then(&color)
                                .map(|v| ((weight(n, "w") * scale).clamp(1., 32.), v))
                        });
                }
            }
            let mut text = String::new();
            if let Some(body) = child(c, "txBody") {
                for (i, p) in body.children().filter(|v| v.has_tag_name("p")).enumerate() {
                    if i > 0 {
                        text.push('\n');
                    }
                    for node in p.descendants() {
                        if node.has_tag_name("br") {
                            text.push('\n');
                        }
                        if node.has_tag_name("t") {
                            text.push_str(node.text().unwrap_or(""));
                        }
                    }
                }
                if let Some(p) = body.descendants().find(|n| n.has_tag_name("pPr"))
                    && let Some(a) = p.attribute("algn")
                {
                    style.push_str(match a {
                        "ctr" => "text-align:center;",
                        "r" => "text-align:right;",
                        _ => "text-align:left;",
                    });
                }
                if let Some(font) = body
                    .descendants()
                    .find(|n| n.has_tag_name("rPr") || n.has_tag_name("defRPr"))
                {
                    if font.attribute("sz").is_some() {
                        style.push_str(&format!(
                            "font-size:{:.2}px;",
                            (weight(font, "sz") * 127. * scale).clamp(6., 300.)
                        ));
                    }
                    if matches!(font.attribute("b"), Some("1" | "true")) {
                        style.push_str("font-weight:bold;");
                    }
                    if matches!(font.attribute("i"), Some("1" | "true")) {
                        style.push_str("font-style:italic;");
                    }
                    if let Some(fg) = child(font, "solidFill").and_then(&color) {
                        style.push_str(&format!("color:#{fg:08x};"));
                    }
                }
            }
            cells.push(cell(&text, &style));
        }
        imported.push(json!({"cells":cells}));
    }
    let mut table = item(imported);
    table["style"] = json!(format!("{bounds}font-size:36px;color:#000000;"));
    table["table"]["rowHeights"] = json!(heights);
    table["table"]["colWidths"] = json!(widths);
    table["table"]["headers"] = json!(header);
    let (size, ink) = border.unwrap_or((1., 0x00000066));
    table["table"]["borderWidth"] = json!(size);
    table["table"]["borderColor"] = json!(format!("#{ink:08x}"));
    dimensions(&table["table"])?;
    Ok((table, count, merged))
}
