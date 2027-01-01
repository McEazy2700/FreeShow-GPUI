use super::{Project, Show, V};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    io::{self, Write},
};

pub(super) fn unlocked(v: &V) -> Result<()> {
    ensure!(
        (v.is_null() || v.is_object())
            && ["locked", "readOnly"]
                .iter()
                .all(|k| v.get(*k).is_none_or(|v| v == false)),
        "The project or affected content is protected"
    );
    Ok(())
}
fn list(v: &V) -> Result<&[V]> {
    if v.is_null() {
        Ok(&[])
    } else {
        v.as_array()
            .map(Vec::as_slice)
            .context("Malformed content list")
    }
}
pub(super) fn project(p: &Project) -> Result<()> {
    let store = p.interchange_data.as_deref().unwrap_or(&V::Null);
    for v in [
        store,
        &store["manifest"],
        &store["manifest"]["project"],
        &store["entries"],
    ] {
        unlocked(v)?;
    }
    Ok(())
}

pub(super) fn locate(p: &Project, selected: usize, key: &str) -> Result<usize> {
    let index = if key == "active" {
        selected
    } else {
        p.shows
            .iter()
            .position(|s| s.key == key)
            .context("Show unavailable")?
    };
    let s = p.shows.get(index).context("Show unavailable")?;
    ensure!(
        !s.key.trim().is_empty()
            && s.key.len() <= 256
            && p.shows.iter().filter(|other| other.key == s.key).count() == 1,
        "Ambiguous show reference"
    );
    let store = p.interchange_data.as_deref().unwrap_or(&V::Null);
    let slot = &store["entries"][&s.key];
    let entry = &slot["entry"];
    unlocked(slot)?;
    unlocked(entry)?;
    ensure!(
        entry["type"].is_null() || entry["type"] == "" || entry["type"] == "show",
        "Choose a show entry"
    );
    Ok(index)
}

// Count the native source bytes without allocating a second JSON buffer.
pub(super) fn budget(s: &Show) -> Result<()> {
    let slides = s.data["slides"].as_object().context("Missing slides")?;
    ensure!(slides.len() <= 5000, "Too many source slides");
    struct Limit(usize);
    impl Write for Limit {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(data.len())
                .ok_or_else(|| io::Error::other("Show exceeds 8 MiB"))?;
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Limit(8 * 1024 * 1024), &s.data)?;
    Ok(())
}

pub(super) fn show(s: &Show) -> Result<()> {
    ensure!(
        s.cues.len() <= 512 && s.data["private"] != true && s.data["archived"] != true,
        "Choose a public show of up to 512 slides"
    );
    for v in [
        &s.data,
        &s.data["timestamps"],
        &s.data["settings"],
        &s.data["meta"],
        &s.data["layouts"][s.layout()],
    ] {
        unlocked(v)?;
    }
    budget(s)?;
    let slides = s.data["slides"].as_object().context("Missing slides")?;
    for (key, slide) in slides {
        ensure!(
            !key.is_empty() && key.len() <= 256 && slide.is_object(),
            "Invalid slide"
        );
        for item in list(&slide["items"])? {
            ensure!(item.is_object(), "Invalid item");
            for line in list(&item["lines"])? {
                ensure!(line.is_object(), "Invalid text line");
                for run in list(&line["text"])? {
                    ensure!(
                        run.is_object() && run["style"].as_str().is_none_or(|s| s.len() <= 8192),
                        "Invalid text run"
                    );
                }
                ensure!(
                    list(&line["chords"])?.iter().all(V::is_object),
                    "Invalid chord list"
                );
            }
        }
    }
    Ok(())
}

// Check all references to the changed sources, including inactive layouts
// and legacy [child, options] references. Avoid an expansion per repeat.
pub(super) fn changed(old: &Show, new: &Show) -> Result<()> {
    let slides = old.data["slides"].as_object().context("Missing slides")?;
    let changed = slides
        .iter()
        .filter_map(|(id, source)| (new.data["slides"][id] != *source).then_some(id.as_str()))
        .collect::<HashSet<_>>();
    let mut groups = changed.clone();
    for (id, slide) in slides {
        if changed.contains(id.as_str()) {
            unlocked(slide)?;
            unlocked(&slide["settings"])?;
            let items = list(&slide["items"])?;
            let after = list(&new.data["slides"][id]["items"])?;
            ensure!(items.len() == after.len(), "Keep existing items");
            for (item, updated) in items.iter().zip(after).filter(|(a, b)| a != b) {
                unlocked(item)?;
                let style = crate::show::string(&item["style"]);
                ensure!(
                    item["hidden"] != true
                        && item["disabled"] != true
                        && crate::decoration::Panel::read(style, [0., 0., 1920., 1080.])
                            .is_none_or(|p| p.opacity > 0.0),
                    "Hidden items must be edited locally"
                );
                for line in list(&item["lines"])? {
                    unlocked(line)?;
                    for nested in list(&line["text"])?.iter().chain(list(&line["chords"])?) {
                        unlocked(nested)?;
                    }
                }
                ensure!(
                    item["actions"] == updated["actions"] && item["src"] == updated["src"],
                    "Cannot change automation or sources"
                );
            }
        }
        for child in list(&slide["children"])? {
            let key = child
                .as_str()
                .or_else(|| child[0].as_str())
                .context("Invalid child reference")?;
            let source = slides.get(key).context("Missing child slide")?;
            ensure!(
                list(&source["children"])?.is_empty(),
                "Nested child groups are unsupported"
            );
            if changed.contains(key) {
                groups.insert(id.as_str());
                unlocked(slide)?;
                if child[1].is_object() {
                    unlocked(&child[1])?;
                }
            }
        }
    }
    for layout in old.data["layouts"]
        .as_object()
        .context("Missing layouts")?
        .values()
    {
        ensure!(layout.is_object(), "Invalid layout");
        for row in list(&layout["slides"])? {
            let id = row["id"].as_str().context("Invalid group reference")?;
            if groups.contains(id) {
                unlocked(layout)?;
                unlocked(row)?;
            }
            if !row["children"].is_null() {
                for (id, options) in row["children"]
                    .as_object()
                    .context("Malformed child options")?
                {
                    if changed.contains(id.as_str()) {
                        unlocked(layout)?;
                        unlocked(row)?;
                        unlocked(options)?;
                    }
                }
            }
        }
    }
    Ok(())
}
