//! Adapter inside quickedit. Reuse its canonical parser, formatter, chord
//! anchors and rich text patcher. Network edits never guess which existing
//! slides were removed or how an occurrence should be detached.
use super::{
    Document, Show, json, merge,
    syntax::{self, Page},
};
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

fn public_document(show: &Show) -> Result<Document> {
    // The local editor can inspect transparent layers. Feedback to an
    // authenticated client must respect the public slide's visibility.
    let doc = Document::existing(show)?;
    let mut checked = std::collections::HashSet::new();
    for cue in &show.cues {
        if checked.insert(cue.id.as_str()) {
            for item in syntax::indices(&show.data["slides"][&cue.id]) {
                ensure!(
                    cue.layers.iter().any(|l| l.item == item
                        && l.editable
                        && l.image.is_none()
                        && l.panel.as_ref().is_none_or(|p| p.opacity > 0.0)),
                    "This show includes hidden text"
                );
            }
        }
    }
    Ok(doc)
}

pub(crate) fn render(show: &Show) -> Result<String> {
    let text = public_document(show)?.encode()?;
    ensure!(text.len() <= 131072, "Show text exceeds 128 KiB");
    Ok(text)
}

fn parse(raw: &str, new: bool) -> Result<Document> {
    let doc = syntax::parse(raw, new)?;
    ensure!(
        !doc.meta.contains_key("notes")
            && doc
                .groups
                .iter()
                .flat_map(|g| &g.pages)
                .all(|p| p.notes.is_none()),
        "Speaker notes cannot be set over the content API"
    );
    ensure!(
        doc.groups.iter().map(|g| g.pages.len()).sum::<usize>() <= 512,
        "Too many slides"
    );
    for group in &doc.groups {
        ensure!(
            group.label.len() <= 256 && !group.label.chars().any(char::is_control),
            "Invalid group name"
        );
        for page in &group.pages {
            for item in &page.boxes {
                ensure!(
                    !item.language.chars().any(char::is_control),
                    "Invalid language tag"
                );
            }
        }
    }
    Ok(doc)
}

fn build(doc: Document, name: &str) -> Result<Show> {
    let raw = doc.encode()?;
    Ok(merge::review(None, name, &raw)?.show)
}
pub(crate) fn create(name: &str, raw: &str) -> Result<Show> {
    build(parse(raw, true)?, name)
}

pub(crate) fn edit(show: &Show, raw: &str, overwrite: bool) -> Result<Show> {
    let parsed = parse(raw, overwrite)?;
    let first = raw
        .trim_start_matches(['\u{feff}', ' ', '\r', '\n', '\t'])
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    let headed = first.starts_with('[') && !first.starts_with("[#") && first.ends_with(']');
    let original = public_document(show)?;
    let mut incoming = parsed;
    // Plain unheaded paragraphs address existing slides by position while
    // preserving the original group boundaries and names.
    if !headed && (incoming.groups.len() == 1 || overwrite && incoming.meta.is_empty()) {
        let mut pages = incoming
            .groups
            .into_iter()
            .flat_map(|g| g.pages)
            .collect::<std::collections::VecDeque<_>>();
        let mut groups = vec![];
        for old in &original.groups {
            ensure!(pages.len() >= old.pages.len(), "Keep every existing page");
            groups.push(syntax::Group {
                label: old.label.clone(),
                pages: pages.drain(..old.pages.len()).collect(),
            });
        }
        groups.extend(pages.into_iter().map(|page| syntax::Group {
            label: "Verse".into(),
            pages: vec![page],
        }));
        incoming.groups = groups;
    }
    ensure!(
        incoming.groups.len() >= original.groups.len(),
        "Keep every existing group"
    );
    let extra = incoming.groups.split_off(original.groups.len());
    let mut next = show.clone();
    for (key, value) in incoming.meta {
        next.data["meta"][key] = json!(value);
    }
    let mut seen: HashMap<&str, (&Page, Option<&str>)> = HashMap::new();
    let mut cues = show.cues.iter();
    let mut budget = 0;
    for (before, after) in original.groups.iter().zip(&incoming.groups) {
        ensure!(
            before.pages.len() == after.pages.len(),
            "Keep child slides in their existing groups"
        );
        for (index, (old, page)) in before.pages.iter().zip(&after.pages).enumerate() {
            let cue = cues.next().context("Missing slide")?;
            let label = (index == 0).then_some(after.label.as_str());
            let desired = (page, label);
            if let Some(prior) = seen.insert(cue.id.as_str(), desired) {
                ensure!(
                    prior == desired,
                    "Repeated slides must receive identical edits"
                );
                continue;
            }
            let slide = &mut next.data["slides"][&cue.id];
            if index == 0 && before.label != after.label {
                slide["group"] = json!(after.label);
                if let Some(global) = syntax::global_group(&after.label) {
                    slide["globalGroup"] = json!(global);
                } else {
                    slide
                        .as_object_mut()
                        .context("Invalid slide")?
                        .remove("globalGroup");
                }
            }
            ensure!(
                old.boxes.len() == page.boxes.len(),
                "Keep every text box marker"
            );
            if old == page {
                continue;
            }
            let indexes = syntax::indices(slide);
            ensure!(
                indexes.len() == page.boxes.len(),
                "Invalid text box mapping"
            );
            for ((n, existing), new) in indexes.into_iter().zip(&old.boxes).zip(&page.boxes) {
                ensure!(
                    existing.language == new.language,
                    "Keep the existing language tags"
                );
                let target = &mut slide["items"][n];
                merge::patch(target, new, &mut budget)?;
            }
        }
    }
    ensure!(cues.next().is_none(), "Missing slide text");
    if !extra.is_empty() {
        let mut added = build(
            Document {
                groups: extra,
                ..Default::default()
            },
            "Extra",
        )?;
        let slides = added.data["slides"]
            .as_object_mut()
            .context("Missing new slides")?;
        for (id, slide) in std::mem::take(slides) {
            ensure!(next.data["slides"].get(&id).is_none(), "Slide ID collision");
            next.data["slides"][&id] = slide;
        }
        next.order().append(added.order());
    }
    Ok(next)
}
