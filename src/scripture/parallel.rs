//! Two independent native text boxes per cue. Split the versions separately
//! within each verse so a long translation cannot shift subsequent verses.
use super::{Browser, edition, saved::Reading};
use crate::{Show, V, json};
use anyhow::{Context, Result, ensure};

pub(super) fn title(refs: &[String]) -> String {
    let Some(first) = refs.first() else {
        return String::new();
    };
    if refs.len() == 1 {
        return first.clone();
    }
    if let Some((ch, n)) = first.rsplit_once(':')
        && let Ok(start) = n.parse::<u32>()
        && refs.iter().enumerate().all(|(i, r)| {
            r.rsplit_once(':').is_some_and(|(c, n)| {
                c == ch
                    && n.parse::<u32>()
                        .ok()
                        .is_some_and(|v| Some(v) == start.checked_add(i as u32))
            })
        })
    {
        return format!(
            "{first}–{}",
            refs.last().unwrap().rsplit_once(':').unwrap().1
        );
    }
    format!("{first} + {} more", refs.len() - 1)
}

fn column(index: usize, reference: &str, version: &str, body: &str) -> V {
    let mut item = crate::show::make_item(&format!("{body}\n{reference}  ·  {version}"));
    let top = 44 + index * 510;
    item["style"] = json!(format!("top:{top}px;left:70px;height:482px;width:1780px;"));
    let lines = item["lines"].as_array_mut().unwrap();
    for line in lines.iter_mut() {
        line["text"][0]["style"] = json!("font-size:54px;color:#ffffff;");
    }
    lines.last_mut().unwrap()["text"][0]["style"] =
        json!("font-size:38px;color:#d2deed;font-weight:bold;");
    item
}

fn metadata(
    data: &mut V,
    num: usize,
    name: &str,
    reference: &str,
    full: &str,
    body: &str,
    last: bool,
) {
    let (left, verse) = reference.rsplit_once(':').unwrap();
    let (book, chapter) = left.rsplit_once(' ').unwrap();
    for (key, value) in [
        ("name", name),
        ("text", body),
        ("reference", reference),
        ("book", book),
        ("chapter", chapter),
        ("verses", verse),
        ("number", verse),
        ("reference_full", full),
        ("reference_last", if last { full } else { "" }),
    ] {
        data[format!("scripture{num}_{key}")] = json!(value);
    }
    data[format!("scripture{num}_book_abbr")] = json!(book.chars().take(3).collect::<String>());
}

fn label(value: &str) -> V {
    if let Ok(n) = value.parse::<u32>()
        && value == n.to_string()
    {
        json!(n)
    } else {
        json!(value)
    }
}

/// FreeShow's activeVerses is a list per chapter. Retain the unabridged
/// references separately so readings spanning books can also round trip.
fn reference(reading: &Reading, versions: &str) -> V {
    let (chapter_label, _) = reading.references[0].rsplit_once(':').unwrap();
    let (book, chapter) = chapter_label.rsplit_once(' ').unwrap();
    let mut verses: Vec<Vec<V>> = Vec::new();
    let mut previous = None;
    for reference in &reading.references {
        let (chapter, number) = reference.rsplit_once(':').unwrap();
        if previous != Some(chapter) {
            previous = Some(chapter);
            verses.push(Vec::new());
        }
        verses.last_mut().unwrap().push(label(number));
    }
    json!({"type":"scripture","data":{
        "collection":versions,"translations":if reading.other.is_some(){2}else{1},"version":versions,"api":false,
        "book":book,"chapter":label(chapter),"verses":verses,"references":reading.references,
        "parallelReferences":reading.parallel
    }})
}

impl Browser {
    pub(super) fn show(&self, reading: &Reading) -> Result<Show> {
        self.show_for(reading, &self.selected)
    }
    pub(super) fn show_for(
        &self,
        reading: &Reading,
        selected: &std::collections::BTreeSet<usize>,
    ) -> Result<Show> {
        let a = self
            .catalog
            .active
            .as_ref()
            .context("Import a Bible first")?;
        let Some(b) = &self.secondary else {
            let mut show = a.passage(selected)?;
            show.data["reference"] = reference(reading, &a.name);
            return Ok(show);
        };
        let title1 = title(&reading.references);
        let title2 = title(&reading.parallel);
        let versions = format!("{} + {}", a.name, b.name);
        let mut rows = vec![];
        for (&i, other) in selected.iter().zip(&reading.parallel) {
            let (r1, t1) = &a.verses[i];
            let (r2, t2) = &b.verses[b
                .locate(other, None)
                .context("Missing parallel reference")?];
            let left = edition::split(t1);
            let right = edition::split(t2);
            // Keep shorter text visible for comparison while the longer
            // translation advances through its remaining parts.
            let n = left.len().max(right.len());
            ensure!(rows.len() + n <= 2000, "Choose a shorter passage");
            for j in 0..n {
                rows.push((
                    r1,
                    left[j.min(left.len() - 1)],
                    r2,
                    right[j.min(right.len() - 1)],
                ));
            }
        }
        ensure!(!rows.is_empty(), "No matching verses");
        let groups = rows
            .iter()
            .map(|(r, _, _, _)| (r.as_str(), ""))
            .collect::<Vec<_>>();
        let mut show = Show::new(&title1, &groups);
        show.data["origin"] = json!("scripture");
        show.data["meta"] = json!({"title":title1,"version":versions});
        show.data["reference"] = reference(reading, &versions);
        for (i, (r1, part1, r2, part2)) in rows.into_iter().enumerate() {
            let slide = &mut show.data["slides"][&show.cues[i].id];
            slide["items"] = json!([column(0, r1, &a.name, part1), column(1, r2, &b.name, part2)]);
            let values = &mut slide["customDynamicValues"];
            values["scripture_name"] = json!(versions);
            values["scripture_text"] = json!(part1);
            let last = i + 1 == show.cues.len();
            metadata(values, 1, &a.name, r1, &title1, part1, last);
            metadata(values, 2, &b.name, r2, &title2, part2, last);
        }
        show.compile()?;
        Ok(show)
    }
}
