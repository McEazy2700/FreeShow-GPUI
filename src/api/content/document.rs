//! set_show accepts a narrowly typed patch or an echo of the public
//! projection. Never replace a local document from its redacted projection.
use super::{Project, Show, V, category, fields, identifier, json, literal, title};
use crate::show::{Layer, string};
use anyhow::{Context, Result, ensure};

fn replacement(items: &V) -> Result<String> {
    let array = items.as_array().context("Expected text boxes")?;
    ensure!(
        array.len() == 1,
        "Use set_plain_text for multiple text boxes"
    );
    let item = &array[0];
    fields(item, &["type", "lines"])?;
    ensure!(
        item.get("type").is_none_or(|v| v == "text"),
        "Only plain text can be set"
    );
    let mut lines = vec![];
    for line in item["lines"].as_array().context("Missing lines")? {
        fields(line, &["text"])?;
        let mut value = String::new();
        for run in line["text"].as_array().context("Missing text")? {
            fields(run, &["value"])?;
            value.push_str(literal(
                run["value"].as_str().context("Expected a text run")?,
                true,
            )?);
        }
        lines.push(value);
    }
    ensure!(!lines.is_empty(), "Use a blank text run to clear a box");
    Ok(lines.join("\n"))
}

fn patch_slide(next: &mut Show, id: &str, doc: &V, projected: &V) -> Result<()> {
    ensure!(projected.is_object(), "Choose a visible layout source");
    fields(doc, &["items", "group", "globalGroup", "children"])?;
    for field in ["globalGroup", "children"] {
        ensure!(
            doc.get(field)
                .is_none_or(|v| Some(v) == projected.get(field)),
            "Group structure cannot be replaced"
        );
    }
    let slide = &mut next.data["slides"][id];
    // A child's group label is inherited in get_show.
    if let Some(group) = doc.get("group") {
        ensure!(
            *group == projected["group"],
            "Use set_plain_text for group names"
        );
    }
    let Some(items) = doc.get("items").filter(|v| **v != projected["items"]) else {
        return Ok(());
    };
    let value = replacement(items)?;
    let entries = slide["items"].as_array_mut().context("Missing text box")?;
    ensure!(
        entries.len() == 1,
        "Use set_plain_text for slides with multiple items"
    );
    let item = &mut entries[0];
    ensure!(
        matches!(string(&item["type"]), "" | "text")
            && item.get("src").is_none()
            && item["lines"].is_array(),
        "Only plain text boxes can be edited"
    );
    let mut layer = Layer::read(0, item);
    ensure!(
        layer.text.len() <= 8192
            && layer.text
                == projected["items"][0]["lines"][0]["text"][0]["value"]
                    .as_str()
                    .unwrap_or(""),
        "This text is hidden or truncated"
    );
    ensure!(
        layer.chords.is_none() || layer.text.split('\n').count() == value.split('\n').count(),
        "Use set_plain_text to edit lines with chord annotations"
    );
    layer.text = value;
    crate::formatting::update(item, &layer, false);
    Ok(())
}

pub(super) fn edit(p: &Project, index: usize, doc: &V) -> Result<Show> {
    let mut next = (*p.shows[index]).clone();
    let projection =
        super::super::snapshot::library("get_show", &json!({"id":"active"}), p, index)?;
    for key in ["layouts", "settings"] {
        ensure!(
            doc.get(key).is_none_or(|v| *v == projection[key]),
            "Layout or settings differ from the active show"
        );
    }
    if let Some(name) = doc.get("name").filter(|n| **n != projection["name"]) {
        next.data["name"] = json!(title(name.as_str().context("Expected a title")?)?);
    }
    if let Some(meta) = doc.get("meta") {
        fields(
            meta,
            &[
                "title",
                "artist",
                "author",
                "composer",
                "publisher",
                "copyright",
                "CCLI",
                "number",
                "year",
                "key",
            ],
        )?;
        for (key, value) in meta.as_object().context("Expected metadata")? {
            let text = literal(value.as_str().context("Expected metadata text")?, false)?;
            ensure!(
                text.len() <= 512,
                "Metadata values are limited to 512 bytes"
            );
            next.data["meta"][key] = json!(text);
        }
    }
    if let Some(v) = doc.get("category") {
        let id = if v.is_null() || v == "" {
            String::new()
        } else {
            identifier(v)?
        };
        category(p, &mut next, &id)?;
    }
    if let Some(slides) = doc.get("slides") {
        for (id, slide) in slides.as_object().context("Expected slide IDs")? {
            patch_slide(&mut next, id, slide, &projection["slides"][id])?;
        }
    }
    Ok(next)
}
