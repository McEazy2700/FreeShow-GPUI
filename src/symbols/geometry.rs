//! A custom slide icon is a monochrome geometric mask. Accept a small SVG
//! subset and rebuild a fresh square document for GPUI's atlas. External
//! references, embedded images, stylesheets, filters and text are excluded.
pub(super) fn checked(raw: &str) -> Option<String> {
    if raw.len() > 32 * 1024 || raw.contains("<!") || raw.contains("<?") {
        return None;
    }
    let doc = roxmltree::Document::parse(raw).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let bounds = root
        .attribute("viewBox")
        .unwrap_or("0 0 24 24")
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f32>().ok())
        .collect::<Option<Vec<_>>>()?;
    let [x, y, w, h]: [f32; 4] = bounds.try_into().ok()?;
    if [x, y, w, h].iter().any(|v| !v.is_finite() || v.abs() > 1e6) || w < 0.01 || h < 0.01 {
        return None;
    }
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="{x} {y} {w} {h}" preserveAspectRatio="xMidYMid meet">"#
    );
    let mut count = 0;
    let mut open = Vec::new();
    for n in root.descendants().filter(|n| n.is_element()) {
        let depth = n.ancestors().take(18).count();
        if depth > 16 {
            return None;
        }
        while open.len() >= depth {
            let tag = open.pop()?;
            svg.push_str(&format!("</{tag}>"));
        }
        open.push(if n == root { "g" } else { n.tag_name().name() });
        let tag = n.tag_name().name();
        if n != root
            && !matches!(
                tag,
                "g" | "circle" | "ellipse" | "rect" | "path" | "polygon" | "polyline" | "line"
            )
        {
            return None;
        }

        if tag != "svg" && tag != "g" {
            count += 1;
        }
        if count > 256 {
            return None;
        }
        svg.push('<');
        svg.push_str(if n == root { "g" } else { tag });
        for a in n.attributes() {
            let key = a.name();
            let val = a.value().trim();
            if matches!(
                key,
                "id" | "class" | "role" | "aria-hidden" | "aria-label" | "version" | "focusable"
            ) {
                continue;
            }
            if n == root && matches!(key, "viewBox" | "height" | "width" | "preserveAspectRatio") {
                continue;
            }
            if !matches!(
                key,
                "d" | "x"
                    | "y"
                    | "x1"
                    | "y1"
                    | "x2"
                    | "y2"
                    | "cx"
                    | "cy"
                    | "rx"
                    | "ry"
                    | "r"
                    | "fill"
                    | "fill-rule"
                    | "fill-opacity"
                    | "stroke"
                    | "stroke-linecap"
                    | "stroke-width"
                    | "stroke-linejoin"
                    | "stroke-opacity"
                    | "opacity"
                    | "width"
                    | "height"
                    | "transform"
                    | "points"
                    | "clip-rule"
            ) {
                return None;
            }
            if !val
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" -.,+#()%\n\r\t".contains(&b))
                || val.to_ascii_lowercase().contains("url")
            {
                return None;
            }
            svg.push_str(&format!(" {key}=\"{val}\""));
        }
        svg.push('>');
    }
    for tag in open.into_iter().rev() {
        svg.push_str(&format!("</{tag}>"));
    }
    svg.push_str("</svg>");
    (count > 0).then_some(svg)
}
