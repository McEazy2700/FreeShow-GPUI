//! FreeShow tables are regular rectangular grids with optional row and
//! column weights. They remain editable native PowerPoint tables.
use super::*;
use crate::decoration::paint;
use drawing::{align, anchor, run, solid};
use gpui::rgba;

fn axis(values: &V, count: usize, pixels: f32) -> Vec<i64> {
    let weights = values.as_array().filter(|list| {
        list.len() == count
            && list
                .iter()
                .all(|v| v.as_f64().is_some_and(|x| (0.00001..=1e10).contains(&x)))
    });
    let length = emu(pixels);
    let total = weights.map_or(count as f64, |v| v.iter().filter_map(V::as_f64).sum());
    let mut processed = 0.;
    let mut previous = 0;
    (0..count)
        .map(|i| {
            processed += weights.and_then(|list| list[i].as_f64()).unwrap_or(1.);
            let edge = ((processed / total * length as f64).round() as i64)
                .clamp(previous + 1, length - (count - i - 1) as i64);
            let n = edge - previous;
            previous = edge;
            n
        })
        .collect()
}

pub(super) fn draw(
    out: &mut String,
    id: usize,
    layer: &Layer,
    item: &V,
    opacity: f32,
    work: &mut Work,
) -> Result<()> {
    let table = &item["table"];
    let rows = table["rows"].as_array().context("Missing table rows")?;
    let cols = rows
        .iter()
        .filter_map(|r| r["cells"].as_array().map(Vec::len))
        .max()
        .unwrap_or(0);
    ensure!(
        (1..=48).contains(&cols) && (1..=128).contains(&rows.len()) && cols * rows.len() <= 1024,
        "Invalid table"
    );
    let header = table["headers"] == true;
    let rect = xfrm(layer.bounds);
    let widths = axis(&table["colWidths"], cols, layer.bounds[2]);
    let heights = axis(&table["rowHeights"], rows.len(), layer.bounds[3]);
    out.push_str(&format!(r#"<p:graphicFrame>
<p:nvGraphicFramePr><p:cNvPr id="{id}" name="Table {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm>{rect}</p:xfrm>
<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl>
<a:tblPr firstRow="{}"/><a:tblGrid>"#,u8::from(header)));
    for w in &widths {
        out.push_str(&format!(r#"<a:gridCol w="{w}"/>"#));
    }
    out.push_str("</a:tblGrid>");
    let width = emu(table["borderWidth"].as_f64().unwrap_or(1.).clamp(0., 32.) as f32);
    let border = if width == 0 {
        "<a:noFill/>".into()
    } else {
        solid(
            paint(string(&table["borderColor"])).unwrap_or(rgba(0xffffff33)),
            opacity,
        )
    };
    let borders = ["L", "R", "T", "B"]
        .into_iter()
        .map(|d| format!(r#"<a:ln{d} w="{width}">{border}</a:ln{d}>"#))
        .collect::<String>();
    for (r, row) in rows.iter().enumerate() {
        out.push_str(&format!(r#"<a:tr h="{}">"#, heights[r]));
        for c in 0..cols {
            work.spend(1)?;
            let cell = &row["cells"][c];
            let style = string(&cell["style"]);
            let horizontal = align(css(style, "text-align").unwrap_or(&layer.align));
            let vertical = anchor(
                css(style, "vertical-align")
                    .or_else(|| css(style, "align-items"))
                    .unwrap_or(&layer.vertical),
            );
            let heading = header && r == 0;
            let bg = css(style, "background-color")
                .or_else(|| css(style, "background"))
                .and_then(paint)
                .or_else(|| heading.then(|| rgba(0xffffff0d)))
                .map_or_else(|| "<a:noFill/>".into(), |c| solid(c, opacity));
            out.push_str(&format!(r#"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn="{horizontal}"><a:buNone/></a:pPr>"#));
            let font = style
                .split(';')
                .filter(|v| !v.trim().starts_with("background"))
                .collect::<Vec<_>>()
                .join(";");
            run(
                out,
                layer,
                string(&cell["text"]),
                &font,
                heading,
                opacity,
                work,
            )?;
            out.push_str(&format!(r#"</a:p></a:txBody><a:tcPr marL="76200" marR="76200" marT="50800" marB="50800" anchor="{vertical}">{borders}{bg}</a:tcPr></a:tc>"#));
        }
        out.push_str("</a:tr>");
    }
    out.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    Ok(())
}
