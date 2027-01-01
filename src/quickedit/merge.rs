//! Match exact groups before matching labels or positions. A move carries
//! its original layout entry, including occurrence-specific automation.
//! Divergent repeats and alternate layouts retain the unchanged source.
use super::*;
use std::collections::{HashMap, HashSet, VecDeque};
use syntax::{Document, Group, Page, Textbox, global_group, indices};

pub(super) struct Review {
    pub show: Show,
    pub removed: usize,
    pub links: usize,
    pub forks: usize,
}
fn pair<T: Eq + std::hash::Hash>(
    old: &[T],
    new: &[T],
    labels: impl Fn(&T) -> &str,
) -> Vec<Option<usize>> {
    // If just one of several repeated occurrences changes, reserve
    // unchanged occurrences in place before matching the remaining edits.
    // When all repeats move together, consume them in original order.
    let mut frequencies = HashMap::new();
    for g in old {
        *frequencies.entry(g).or_insert(0isize) += 1;
    }
    for g in new {
        *frequencies.entry(g).or_insert(0isize) -= 1;
    }
    let mut exact = HashMap::new();
    let mut used = vec![false; old.len()];
    let mut result = vec![None; new.len()];
    for (i, g) in old.iter().enumerate() {
        if frequencies[g] > 0 && new.get(i) == Some(g) {
            used[i] = true;
            result[i] = Some(i);
        } else {
            exact.entry(g).or_insert_with(VecDeque::new).push_back(i);
        }
    }
    for (i, g) in new.iter().enumerate() {
        if result[i].is_none()
            && let Some(n) = exact.get_mut(g).and_then(VecDeque::pop_front)
        {
            used[n] = true;
            result[i] = Some(n);
        }
    }
    let mut named = HashMap::new();
    for (i, g) in old.iter().enumerate() {
        if !used[i] && !labels(g).is_empty() {
            named
                .entry(labels(g))
                .or_insert_with(VecDeque::new)
                .push_back(i);
        }
    }
    for (i, g) in new.iter().enumerate() {
        if result[i].is_none()
            && let Some(n) = named.get_mut(labels(g)).and_then(VecDeque::pop_front)
        {
            used[n] = true;
            result[i] = Some(n);
        }
    }
    if old.len() == new.len() {
        let mut left = used
            .iter()
            .enumerate()
            .filter_map(|(i, u)| (!u).then_some(i));
        for slot in result.iter_mut().filter(|s| s.is_none()) {
            *slot = left.next();
        }
    } else {
        for (i, slot) in result.iter_mut().enumerate() {
            if slot.is_none() && used.get(i) == Some(&false) {
                *slot = Some(i);
            }
        }
    }
    result
}
fn new_item(index: usize, count: usize, base: Option<&V>) -> V {
    let mut t = crate::show::make_item("");
    if let Some(other) = base {
        for key in ["align", "style", "auto", "autoFontSize", "textFit"] {
            if let Some(v) = other.get(key) {
                t[key] = v.clone();
            }
        }
        let line = &other["lines"][0];
        if let Some(style) = line["text"][0]["style"].as_str() {
            t["lines"][0]["text"][0]["style"] = json!(style);
        }
        if line["align"].is_string() {
            t["lines"][0]["align"] = line["align"].clone();
        }
    } else if count > 1 {
        let h = 904. / count as f32;
        let top = 88. + index as f32 * h;
        t["style"] = json!(format!(
            "left:50px;top:{top:.2}px;width:1820px;height:{h:.2}px;"
        ));
    }
    t
}
pub(super) fn patch(t: &mut V, b: &Textbox, budget: &mut usize) -> Result<()> {
    let mut layer = Layer::read(0, t);
    let old = chords::encode(&layer.text, layer.chords.as_deref());
    if old != b.raw {
        let (text, sheet) = chords::parse(&b.raw);
        layer.text = text;
        if t["lines"].as_array().is_some_and(Vec::is_empty) {
            t["lines"] = json!([{"text":[{"value":"","style":"font-size:92px;"}]}]);
        }
        // Imported styles may be much larger than the text itself. Bound
        // style expansion before applying it to newly inserted lines.
        let lines = t["lines"].as_array().context("Missing text box lines")?;
        let extra = layer.text.split('\n').count().saturating_sub(lines.len());
        if extra > 0 {
            let width = lines
                .iter()
                .map(|line| string(&line["text"][0]["style"]).len())
                .max()
                .unwrap_or_default();
            charge(budget, extra.saturating_mul(width))?;
        }
        crate::formatting::update(t, &layer, false);
        chords::apply(t, &sheet)?;
    }
    if string(&t["language"]) != b.language {
        if b.language.is_empty() {
            t.as_object_mut()
                .context("Invalid text box")?
                .remove("language");
        } else {
            t["language"] = json!(b.language);
        }
    }
    Ok(())
}
fn charge(budget: &mut usize, bytes: usize) -> Result<()> {
    *budget = budget.saturating_add(bytes);
    ensure!(
        *budget <= 48 * 1024 * 1024,
        "Quick edit would copy over 48 MiB of slide data"
    );
    Ok(())
}
fn page_data(
    slide: &mut V,
    page: &Page,
    group: Option<&str>,
    base: Option<&V>,
    budget: &mut usize,
) -> Result<()> {
    if let Some(name) = group
        && slide["group"].as_str() != Some(name)
    {
        slide["group"] = json!(name);
        if let Some(global) = global_group(name) {
            slide["globalGroup"] = json!(global);
        } else {
            slide.as_object_mut().unwrap().remove("globalGroup");
        }
    }
    if let Some(notes) = &page.notes {
        slide["notes"] = json!(notes);
    }
    let old = indices(slide);
    ensure!(
        page.boxes.len() >= old.len(),
        "Keep all existing text box markers. Clear their text or remove boxes in Edit"
    );
    if page.boxes.is_empty() {
        return Ok(());
    }
    if slide["items"].is_null() {
        slide["items"] = json!([]);
    }
    let items = slide["items"]
        .as_array_mut()
        .context("Invalid slide items")?;
    for (index, &i) in old.iter().enumerate() {
        patch(&mut items[i], &page.boxes[index], budget)?;
    }
    // FreeShow numbers boxes from front to back. Insert at the back so
    // retained boxes and non-text items never swap z-order.
    for (i, b) in page.boxes.iter().enumerate().skip(old.len()) {
        let source = base.and_then(|s| indices(s).get(i).map(|&idx| &s["items"][idx]));
        let mut item = new_item(i, page.boxes.len(), source);
        charge(budget, serde_json::to_vec(&item)?.len())?;
        patch(&mut item, b, budget)?;
        items.insert(0, item);
    }
    Ok(())
}
fn fresh(label: &str) -> V {
    json!({"group":null,"settings":{},"color":format!("#{:06x}",crate::show::group_color(label)),"notes":"","items":[]})
}
fn source_ids(parent: &str, slides: &V) -> Vec<String> {
    std::iter::once(parent.to_owned())
        .chain(
            slides[parent]["children"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c.as_str().or_else(|| c[0].as_str()))
                .map(str::to_owned),
        )
        .collect()
}
fn child_key(value: &V) -> &str {
    value.as_str().or_else(|| value[0].as_str()).unwrap_or("")
}
struct Variant {
    id: String,
    children: Vec<(String, String)>,
}
impl Variant {
    fn entry(&self, mut entry: V) -> V {
        entry["id"] = json!(self.id);
        if let Some(opts) = entry["children"].as_object_mut() {
            let mut old = std::mem::take(opts);
            for (from, to) in &self.children {
                if let Some(v) = old.remove(from) {
                    opts.insert(to.clone(), v);
                }
            }
        }
        entry
    }
}
struct Build<'a> {
    source: &'a V,
    protected: HashSet<String>,
    cloned: usize,
    forks: usize,
}
impl Build<'_> {
    fn variant(
        &mut self,
        out: &mut V,
        group: &Group,
        prev: Option<(&str, &Group)>,
    ) -> Result<Variant> {
        let mut refs = vec![];
        let mut opts = vec![];
        let parent = prev.map(|(key, _)| key);
        let ids = parent
            .map(|key| source_ids(key, self.source))
            .unwrap_or_default();
        let fork = parent.is_some_and(|id| self.protected.contains(id));
        self.forks += usize::from(fork);
        let dest = parent
            .filter(|_| !fork)
            .map(str::to_owned)
            .unwrap_or_else(id);
        let mut slots = vec![parent.map(|_| 0usize)];
        if let Some((_, old)) = prev {
            ensure!(ids.len() == old.pages.len(), "Invalid child slide list");
            slots.extend(
                pair(&old.pages[1..], &group.pages[1..], |_| "")
                    .into_iter()
                    .map(|v| v.map(|i| i + 1)),
            );
        }
        for (i, page) in group.pages.iter().enumerate() {
            let index = slots.get(i).copied().flatten();
            let source = index.map(|n| &ids[n]);
            let mut data = if let Some(key) = source {
                let original = &self.source[key];
                charge(&mut self.cloned, serde_json::to_vec(original)?.len())?;
                original.clone()
            } else {
                fresh(&group.label)
            };
            if index.and_then(|n| prev.map(|(_, g)| &g.pages[n])) != Some(page)
                || (i == 0 && prev.is_some_and(|(_, g)| g.label != group.label))
            {
                page_data(
                    &mut data,
                    page,
                    (i == 0).then_some(group.label.as_str()),
                    parent
                        .filter(|_| source.is_none())
                        .map(|key| &self.source[key]),
                    &mut self.cloned,
                )?;
            }
            if i == 0 {
                out[&dest] = data;
                continue;
            }
            let target = source
                .filter(|k| !fork && !self.protected.contains(*k))
                .cloned()
                .unwrap_or_else(id);
            let mut link = V::Null;
            if let Some(k) = source {
                opts.push((k.clone(), target.clone()));
                link = self.source[parent.unwrap()]["children"][index.unwrap() - 1].clone();
            }
            if link.is_array() {
                link[0] = json!(target);
            } else {
                link = json!(target);
            }
            refs.push(link);
            out[&target] = data;
        }
        if !refs.is_empty() || out[&dest]["children"].is_array() {
            out[&dest]["children"] = V::Array(refs);
        }
        Ok(Variant {
            id: dest,
            children: opts,
        })
    }
}
pub(super) fn ensure_editable(s: &Show) -> Result<()> {
    ensure!(
        s.data["locked"] != true && s.data["layouts"][s.layout()]["locked"] != true,
        "This show or layout is locked"
    );
    for c in &s.cues {
        let slide = &s.data["slides"][&c.id];
        ensure!(
            slide["locked"] != true
                && s.options(c)["locked"] != true
                && !slide["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|t| t["locked"] == true),
            "A slide or item is locked. Unlock it before using Quick edit"
        );
    }
    Ok(())
}
fn retained(s: &Show) -> HashSet<String> {
    let mut used = HashSet::new();
    for (key, layout) in s.data["layouts"].as_object().into_iter().flatten() {
        if key == s.layout() {
            continue;
        }
        used.extend(
            layout["slides"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["id"].as_str())
                .map(str::to_owned),
        );
    }
    let mut owner = HashMap::new();
    for (key, slide) in s.data["slides"].as_object().into_iter().flatten() {
        for child in slide["children"]
            .as_array()
            .into_iter()
            .flatten()
            .map(child_key)
        {
            if used.contains(key) || owner.insert(child, key).is_some() {
                used.insert(child.to_owned());
            }
        }
    }
    used
}
pub(super) fn review(old: Option<&Show>, name: &str, text: &str) -> Result<Review> {
    let new = old.is_none();
    let doc = syntax::parse(text, new)?;
    let mut out = if let Some(s) = old {
        ensure_editable(s)?;
        s.clone()
    } else {
        let mut s = Show::new("", &[]);
        s.data["slides"] = json!({});
        s.order().clear();
        for (&k, v) in &doc.meta {
            if k == "notes" {
                let key = s.layout().to_owned();
                s.data["layouts"][key]["notes"] = json!(v);
            } else {
                s.data["meta"][k] = json!(v);
            }
        }
        s
    };
    let title = if new && name.trim().is_empty() {
        doc.meta
            .get("title")
            .cloned()
            .or_else(|| {
                doc.groups[0].pages[0].boxes.first().map(|b| {
                    chords::parse_line(b.raw.lines().next().unwrap_or(""))
                        .0
                        .chars()
                        .take(60)
                        .collect()
                })
            })
            .unwrap_or_default()
    } else {
        name.to_owned()
    };
    ensure!(
        !title.trim().is_empty() && title.len() <= 512,
        "Enter a show title up to 512 bytes"
    );
    out.data["name"] = json!(title);
    let original = old.map(Document::existing).transpose()?.unwrap_or_default();
    let entries = std::mem::take(out.order());
    ensure!(
        entries.len() == original.groups.len(),
        "Layout no longer matches slide groups"
    );
    let slots = pair(&original.groups, &doc.groups, |g| &g.label);
    let removed = entries.len() - slots.iter().flatten().count();
    let mut protected = old.map(retained).unwrap_or_default();
    let mut variants = HashMap::new();
    for (g, slot) in doc.groups.iter().zip(&slots) {
        if let Some(j) = slot {
            let key = string(&entries[*j]["id"]);
            if variants.insert(key, g).is_some_and(|other| other != g) {
                protected.insert(key.to_owned());
            }
        }
    }
    let mut build = Build {
        source: old.map_or(&V::Null, |s| &s.data["slides"]),
        protected,
        cloned: 0,
        forks: 0,
    };
    let mut cache = HashMap::new();
    let mut linked = HashMap::new();
    let mut initial = HashSet::new();
    let mut order = vec![];
    for (group, slot) in doc.groups.iter().zip(slots) {
        let prior = slot.map(|j| (string(&entries[j]["id"]), &original.groups[j]));
        let mut entry = slot
            .map(|j| entries[j].clone())
            .unwrap_or_else(|| json!({}));
        if let Some((_, prev)) = prior
            && prev == group
        {
            // Exact matches keep even extension data we don't interpret.
        } else if slot.is_none()
            && let Some(existing) = linked.get(group)
        {
            entry["id"] = json!(existing);
        } else {
            let k = (prior.map(|p| p.0), group);
            let v = match cache.entry(k) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(build.variant(&mut out.data["slides"], group, prior)?)
                }
            };
            entry = v.entry(entry);
        }
        let key = string(&entry["id"]).to_owned();
        linked.entry(group).or_insert_with(|| key.clone());
        initial.insert(key);
        order.push(entry);
    }
    let links = order.len() - initial.len();
    *out.order() = order;
    if let Some(s) = old {
        let mut remove = s.cues.iter().map(|c| c.id.as_str()).collect::<HashSet<_>>();
        for layout in out.data["layouts"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(_, l)| l)
        {
            for r in layout["slides"].as_array().into_iter().flatten() {
                remove.remove(string(&r["id"]));
            }
        }
        for (key, slide) in out.data["slides"].as_object().into_iter().flatten() {
            if remove.contains(key.as_str()) {
                continue;
            }
            for child in slide["children"].as_array().into_iter().flatten() {
                remove.remove(child_key(child));
            }
        }
        out.data["slides"]
            .as_object_mut()
            .unwrap()
            .retain(|k, _| !remove.contains(k.as_str()));
    }
    if old.is_none_or(|s| s.data != out.data) {
        out.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        out.compile()?;
    }
    Ok(Review {
        show: out,
        removed,
        links,
        forks: build.forks,
    })
}
