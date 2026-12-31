//! ProPresenter 4–6 XML uses several wrappers for the same objects. Match
//! object tags and ivar names rather than depending on specific array indices.
use super::*;
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
type Node<'a> = roxmltree::Node<'a, 'a>;
fn attr<'a>(n: Node<'a>, key: &str) -> &'a str {
    n.attribute(key).unwrap_or_default()
}
fn prop<'a>(n: Node<'a>, name: &str) -> &'a str {
    n.attribute(name)
        .or_else(|| {
            n.children()
                .find(|v| attr(*v, "rvXMLIvarName") == name)
                .and_then(|v| v.text())
        })
        .unwrap_or_default()
}
fn floats(raw: &str) -> Vec<f64> {
    raw.split(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '+'))
        .filter(|p| !p.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .take(8)
        .collect()
}
fn rect(raw: &str) -> Option<[f64; 4]> {
    let f = floats(raw);
    match f.as_slice() {
        [x, y, _, w, h, _] => Some([*x, *y, *w, *h]),
        [x, y, w, h, ..] => Some([*x, *y, *w, *h]),
        _ => None,
    }
}
fn accent(raw: &str) -> Option<String> {
    if raw.starts_with('#') && raw.len() == 7 && raw.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
    {
        return Some(raw.into());
    }
    let rgb = floats(raw);
    Some(color(rgb.get(..3)?.try_into().ok()?))
}
fn decode(raw: &str) -> Result<Vec<u8>> {
    ensure!(raw.len() <= 3 * 1024 * 1024, "Overlarge text element");
    if raw.starts_with("{\\rtf") {
        return Ok(raw.as_bytes().to_vec());
    }
    let compact = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect::<Vec<_>>();
    let bytes = STANDARD
        .decode(&compact)
        .or_else(|_| STANDARD_NO_PAD.decode(&compact))?;
    ensure!(bytes.len() <= 2 * 1024 * 1024, "Text element exceeds 2 MiB");
    Ok(bytes)
}
fn plain_text(raw: &str, budget: &mut Budget) -> Result<rtf::Text> {
    let bytes = decode(raw)?;
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        ensure!(bytes.len() % 2 == 0, "Truncated ProPresenter UTF-16 text");
        let cv = if bytes[0] == 255 {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        String::from_utf16(
            &bytes[2..]
                .chunks_exact(2)
                .map(|s| cv([s[0], s[1]]))
                .collect::<Vec<_>>(),
        )?
    } else {
        String::from_utf8(bytes)?
    };
    rtf::plain(
        text.trim_start_matches('\u{feff}').trim_end_matches('\0'),
        budget,
    )
}
fn slide(n: Node<'_>, view: [f64; 3], budget: &mut Budget) -> Result<Slide> {
    budget.slide()?;
    let mut slide = Slide {
        label: attr(n, "label").into(),
        notes: attr(n, "notes").into(),
        disabled: matches!(attr(n, "enabled"), "false" | "0" | "NO"),
        ..Default::default()
    };
    if matches!(attr(n, "drawingBackgroundColor"), "true" | "YES" | "1") {
        slide.fill = accent(prop(n, "backgroundColor"));
    }
    for node in n.descendants().filter(|v| v.is_element()) {
        match node.tag_name().name() {
            "RVVideoElement" | "RVImageElement" => {
                let path = attr(node, "source");
                if !path.is_empty() && node.ancestors().any(|v| v.has_tag_name("RVMediaCue")) {
                    slide.background = path.into();
                } else if !path.is_empty() {
                    budget.warn("foreground media");
                }
            }
            "RVTextElement" => {
                budget.item()?;
                if matches!(attr(node, "hidden"), "true" | "YES" | "1") {
                    continue;
                }
                let raw = prop(node, "RTFData");
                let mut plain = prop(node, "PlainText");
                if plain.is_empty() {
                    plain = node
                        .children()
                        .find(|v| {
                            v.has_tag_name("NSString") && v.attribute("rvXMLIvarName").is_none()
                        })
                        .and_then(|v| v.text())
                        .unwrap_or_default();
                }
                let text = if !raw.is_empty() {
                    match decode(raw).and_then(|d| rtf::read(&d, view[0], budget)) {
                        Ok(t) if !t.plain.trim().is_empty() || plain.is_empty() => t,
                        Err(e) if plain.is_empty() => return Err(e),
                        _ => {
                            budget.warn("plain-text fallback");
                            plain_text(plain, budget)?
                        }
                    }
                } else if !plain.is_empty() {
                    plain_text(plain, budget)?
                } else {
                    budget.warn("empty text fields");
                    continue;
                };
                if text.plain.trim() == "Double-click to edit" {
                    continue;
                }
                let bounds = rect(prop(node, "position")).or_else(|| rect(prop(node, "bounds")));
                let vertical = match attr(node, "verticalAlignment") {
                    "0" | "top" => "flex-start",
                    "2" | "bottom" => "flex-end",
                    _ => "center",
                };
                slide.items.push(text_item(text, bounds, view, vertical));
            }
            "RVShapeElement" | "RVWebElement" | "RVTransition" => {
                budget.warn("shapes, web objects or transitions")
            }
            _ => {}
        }
    }
    Ok(slide)
}
pub(super) fn read(source: &str) -> Result<Deck> {
    let doc = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("RVPresentationDocument"),
        "Expected ProPresenter presentation XML"
    );
    for n in root.descendants().filter(|v| v.is_element()) {
        ensure!(
            n.ancestors().take(65).count() <= 64,
            "XML nested too deeply"
        );
        let tag = n.tag_name().name();
        if matches!(
            tag,
            "RVDisplaySlide" | "RVSlideGrouping" | "RVSongArrangement"
        ) {
            ensure!(
                !n.ancestors().skip(1).any(|a| a.has_tag_name(tag)),
                "Invalid nested ProPresenter group"
            );
        }
    }
    let dims = floats(prop(root, "docTypeSize"));
    let view = match dims.as_slice() {
        [w, h, ..] => canvas(*w, *h),
        _ => canvas(1920., 1080.),
    };
    let mut deck = Deck {
        key: attr(root, "uuid").into(),
        title: title(attr(root, "name"), attr(root, "CCLISongTitle")).into(),
        notes: attr(root, "notes").into(),
        selected: attr(root, "selectedArrangement").into(),
        meta: json!({"title":attr(root,"CCLISongTitle"),"author":attr(root,"CCLIAuthor"),"publisher":attr(root,"CCLIPublisher"),
        "year":attr(root,"CCLICopyrightYear"),"artist":attr(root,"CCLIArtistCredits"),"CCLI":attr(root,"CCLISongNumber")}),
        ..Default::default()
    };
    for node in root.descendants().filter(|v| v.is_element()) {
        match node.tag_name().name() {
            "RVSlideGrouping" => {
                let mut group = Group {
                    title: attr(node, "name").into(),
                    key: attr(node, "uuid").into(),
                    accent: accent(attr(node, "color")),
                    ..Default::default()
                };
                for s in node
                    .descendants()
                    .filter(|s| s.has_tag_name("RVDisplaySlide"))
                {
                    group.slides.push(slide(s, view, &mut deck.budget)?);
                }
                deck.groups.push(group);
            }
            "RVDisplaySlide" if !node.ancestors().any(|v| v.has_tag_name("RVSlideGrouping")) => {
                deck.groups.push(Group {
                    key: attr(node, "uuid").into(),
                    accent: accent(attr(node, "highlightColor")),
                    slides: vec![slide(node, view, &mut deck.budget)?],
                    ..Default::default()
                })
            }
            "RVSongArrangement" => {
                let order = node
                    .descendants()
                    .filter(|c| c.has_tag_name("NSString"))
                    .filter_map(|v| v.text())
                    .map(|v| v.trim().to_owned())
                    .collect();
                deck.plans.push(Arrangement {
                    key: attr(node, "uuid").into(),
                    name: attr(node, "name").into(),
                    order,
                });
            }
            _ => {}
        }
    }
    Ok(deck)
}
