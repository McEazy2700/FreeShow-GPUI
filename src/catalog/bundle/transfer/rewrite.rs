//! Rewrite typed references only. A slide's local media or layout key, a
//! filename, a tag and an action can all have the same spelling.
use super::*;
use crate::{
    overlays::Card,
    show::{ext, local_file},
};
use std::path::Path;

type Table = &'static str;

fn definition<'a>(p: &'a Project, table: Table, key: &str) -> Option<&'a V> {
    let m = &metadata(p)["manifest"];
    if table == "overlays"
        && let Some(card) = p.overlays.iter().find(|c| c.key == key)
    {
        return Some(card.source());
    }
    if let Some(tag) = table.strip_prefix("tag:") {
        m["tags"][tag].get(key)
    } else {
        m[table].get(key)
    }
}

fn index(v: &V) -> Result<usize> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .context("Invalid action position")
}

impl Transfer<'_> {
    fn show_key(&mut self, old: &str) -> Result<String> {
        if old == "active" {
            return Ok(old.into());
        }
        let assigned = self
            .show_ids
            .get(old)
            .and_then(Clone::clone)
            .context("Show action requires an unambiguous target in the selected rows")?;
        self.referenced_shows.insert(assigned.clone());
        Ok(assigned)
    }

    pub(super) fn replace(&mut self, table: Table, v: &mut V) -> Result<()> {
        if v.is_null() || *v == "" {
            return Ok(());
        }
        let key = v
            .as_str()
            .with_context(|| format!("Invalid {table} reference"))?;
        let new = if table == "shows" {
            self.show_key(key)?
        } else {
            self.link(table, key)?
        };
        if new != key {
            *v = V::String(new);
        }
        Ok(())
    }
    fn many(&mut self, table: Table, values: &mut V) -> Result<()> {
        if !values.is_null() {
            let list = values
                .as_array_mut()
                .with_context(|| format!("Invalid {table} list"))?;
            for v in list {
                self.replace(table, v)?;
            }
        }
        Ok(())
    }
    // Resolve children first. An otherwise identical action may have to
    // become a separate definition when one of its nested targets changes.
    pub(super) fn link(&mut self, table: Table, old: &str) -> Result<String> {
        ensure!(
            !old.is_empty() && old.len() <= 4096,
            "Invalid {table} identifier"
        );
        let pair = (table, old.to_owned());
        if let Some(assigned) = self.remapped.get(&pair) {
            return Ok(assigned.clone());
        }
        ensure!(
            self.remapped.len() + self.visiting.len() < 20_000,
            "Too many dependencies"
        );
        ensure!(
            self.visiting.len() < 16 && self.visiting.insert(pair.clone()),
            "Circular or deeply nested {table} link"
        );
        let source = self.source;
        let original = definition(source, table, old);
        if table == "categories"
            && original.is_none()
            && matches!(old, "song" | "presentation")
            && definition(&self.dst, table, old).is_none()
        {
            self.visiting.remove(&pair);
            return Ok(old.to_owned());
        }
        let original = original.with_context(|| {
            format!(
                "Missing {table} definition • {}",
                old.chars().take(80).collect::<String>()
            )
        })?;
        ensure!(original.is_object(), "Invalid {table} definition");
        self.budget.charge(original)?;
        let mut item = original.clone();
        if let Some(tags) = item.get_mut("tags") {
            match table {
                "actions" => self.many("tag:action", tags)?,
                "variables" => self.many("tag:variable", tags)?,
                "media" => self.many("tag:media", tags)?,
                _ => {}
            }
        }
        if !table.starts_with("tag:") && table != "categories" && table != "media" {
            self.walk(&mut item)?;
        }
        let existing = definition(&self.dst, table, old);
        let assigned = if existing == Some(&item) {
            old.to_string()
        } else if table == "variables"
            && let Some(key) = self.dst_names.get(&normalized(string(&item["name"])))
        {
            let key = key
                .as_deref()
                .context("Ambiguous variable name in this project")?;
            ensure!(
                definition(&self.dst, table, key) == Some(&item),
                "A different variable has the same name. Rename it before copying"
            );
            key.into()
        } else {
            ensure!(
                table != "media" || existing.is_none(),
                "Conflicting media settings for the same local path"
            );
            let key = if existing.is_some() {
                id()
            } else {
                old.to_string()
            };
            if item["id"] == old && key != old {
                item["id"] = json!(key);
            }
            self.insert(table, old, &key, item)?;
            key
        };
        self.visiting.remove(&pair);
        self.remapped.insert(pair, assigned.clone());
        Ok(assigned)
    }
    fn insert(&mut self, table: Table, original: &str, key: &str, value: V) -> Result<()> {
        let meta = &metadata(&self.dst)["manifest"];
        if table == "overlays" {
            let count =
                meta["overlays"].as_object().map_or(0, |m| m.len()) + self.dst.overlays.len();
            ensure!(count < 4096, "Too many overlays");
            let mut doc = json!({});
            if let Some(card) = self.source.overlays.iter().find(|o| o.key == original) {
                for (field, extra) in card.history_document().as_object().into_iter().flatten() {
                    if field != "overlay" {
                        self.budget.charge(extra)?;
                        doc[field] = extra.clone();
                    }
                }
            }
            doc["overlay"] = value;
            self.dst.overlays.push(Card::read(key.to_owned(), doc)?);
            return Ok(());
        }
        if table == "variables" {
            ensure!(
                meta["project"]
                    .get("variablesLocked")
                    .is_none_or(|v| v == false),
                "Project variables are locked"
            );
            let name = normalized(string(&value["name"]));
            ensure!(!name.is_empty(), "Variable has no name");
            alias(&mut self.dst_names, &name, key);
        }
        let manifest = &mut self.store()["manifest"];
        let target = if let Some(tag) = table.strip_prefix("tag:") {
            object(&manifest["tags"])?;
            &mut manifest["tags"][tag]
        } else {
            &mut manifest[table]
        };
        object(target)?;
        let size = target.as_object().map_or(0, |m| m.len());
        let max = match table {
            "variables" => 512,
            "actions" => 256,
            _ => 20_000,
        };
        ensure!(size < max, "Too many {table} entries");
        ensure!(target.get(key).is_none(), "Duplicate {table} identifier");
        target[key] = value;
        Ok(())
    }

    pub(super) fn media(&mut self, raw: &str, kind: &str) -> Result<()> {
        if raw.is_empty() || raw.starts_with("data:") {
            return Ok(());
        }
        let path = Path::new(raw);
        let suffix = ext(path);
        let audio = kind == "audio"
            || matches!(
                suffix.as_str(),
                "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
            );
        if !audio
            && !matches!(kind, "video" | "image")
            && !matches!(
                suffix.as_str(),
                "jpg"
                    | "jpeg"
                    | "png"
                    | "webp"
                    | "gif"
                    | "bmp"
                    | "mp4"
                    | "mov"
                    | "webm"
                    | "avi"
                    | "mkv"
                    | "m4v"
                    | "wmv"
            )
        {
            return Ok(());
        }
        ensure!(
            raw.len() <= 4096
                && !raw.contains("://")
                && !raw.chars().any(char::is_control)
                && local_file(path),
            "Only local media can be copied"
        );
        if definition(self.source, "media", raw).is_some() {
            self.link("media", raw)?;
        }
        let (seen, paths) = if audio {
            (&mut self.audio_paths, &mut self.dst.audio)
        } else {
            (&mut self.media_paths, &mut self.dst.media)
        };
        if seen.insert(path.to_owned()) {
            ensure!(paths.len() < 50_000, "Too many media files");
            paths.push(path.to_owned());
        }
        Ok(())
    }

    fn named_variable(&mut self, raw: &str) -> Result<()> {
        let key = normalized(raw);
        let main = key.split(['?', '|']).next().unwrap_or("");
        let slot = main
            .rsplit_once('#')
            .filter(|(_, n)| n.parse::<usize>().is_ok())
            .map_or(main, |(k, _)| k);
        let offset = slot
            .rfind(['+', '-'])
            .filter(|&i| slot[i..].parse::<i64>().is_ok())
            .map_or(slot, |i| &slot[..i]);
        let base = offset.split_once("__").map_or(offset, |(k, _)| k);
        let plain = base.strip_suffix("_history").unwrap_or(base);
        let id = [main, slot, offset, base, plain]
            .into_iter()
            .find_map(|name| self.src_names.get(name))
            .context("Missing variable used by the selection")?
            .clone()
            .context("Ambiguous variable name in the source project")?;
        self.link("variables", &id)?;
        Ok(())
    }

    fn dynamic(&mut self, text: &mut String) -> Result<()> {
        if !text.contains('{') {
            return Ok(());
        }
        let mut at = None;
        let mut start = 0;
        let mut output = String::new();
        for (pos, ch) in text.char_indices() {
            if ch == '{' {
                at = Some(pos + 1);
            }
            if ch != '}' {
                continue;
            }
            let Some(i) = at.take().filter(|i| pos - *i <= 256) else {
                continue;
            };
            let raw = &text[i..pos];
            if let Some(key) = raw.strip_prefix("#var:") {
                let mapped = self.link("variables", key)?;
                if key != mapped {
                    output.push_str(&text[start..i + 5]);
                    output.push_str(&mapped);
                    start = pos;
                }
            } else if let Some(name) = raw
                .strip_prefix('$')
                .or_else(|| raw.strip_prefix("variable_set_"))
                .or_else(|| raw.strip_prefix("variable_"))
            {
                self.named_variable(name)?;
            }
        }
        if start != 0 {
            output.push_str(&text[start..]);
            *text = output;
        }
        Ok(())
    }

    // Rich-text formatting can split a field across several runs. Keep
    // the field split at the closing brace so visiting each run later
    // cannot process a replacement ID as though it were a source ID.
    fn split_fields(&mut self, runs: &mut [V]) -> Result<()> {
        if runs.len() < 2 {
            return Ok(());
        }
        let mut opened = None;
        let mut field = String::new();
        let mut edits = vec![];
        for (n, run) in runs.iter().enumerate() {
            for (i, ch) in string(&run["value"]).char_indices() {
                if ch == '{' {
                    opened = Some((n, i));
                    field.clear();
                }
                if let Some((first, start)) = opened {
                    field.push(ch);
                    if field.len() > 258 {
                        opened = None;
                    } else if ch == '}' {
                        opened = None;
                        if first != n {
                            let mut mapped = field.clone();
                            self.dynamic(&mut mapped)?;
                            if mapped != field {
                                mapped.pop();
                                edits.push((first, start, n, i, mapped));
                            }
                        }
                    }
                }
            }
        }
        for (first, start, last, end, mapped) in edits.into_iter().rev() {
            if let V::String(s) = &mut runs[first]["value"] {
                s.replace_range(start.., &mapped);
            }
            for run in &mut runs[first + 1..last] {
                if let Some(V::String(s)) = run.get_mut("value") {
                    s.clear();
                }
            }
            if let V::String(s) = &mut runs[last]["value"] {
                s.drain(..end);
            }
        }
        Ok(())
    }

    fn action(&mut self, name: &str, args: &mut V) -> Result<()> {
        let key = name.split(':').next().unwrap_or("");
        let table = match key {
            "run_action" => Some("actions"),
            "id_select_overlay" | "id_clear_overlay" => Some("overlays"),
            "id_start_effect" | "id_stop_effect" => Some("effects"),
            "id_select_show" | "start_show" => Some("shows"),
            "change_variable" if args["id"].is_string() => Some("variables"),
            "change_variable" if args["name"].is_string() => {
                self.named_variable(string(&args["name"]))?;
                None
            }
            "change_variable" => {
                anyhow::bail!("Choose a named variable instead of an index before copying")
            }
            "index_select_overlay" => {
                let n = index(&args["index"])?;
                let id = self
                    .source
                    .overlays
                    .get(n)
                    .context("Unavailable numbered overlay")?
                    .key
                    .clone();
                let mapped = self.link("overlays", &id)?;
                args["index"] = json!(
                    self.dst
                        .overlays
                        .iter()
                        .position(|o| o.key == mapped)
                        .context("Missing overlay")?
                );
                None
            }
            "index_select_project_item" | "index_select_project_show" => {
                let n = index(&args["index"])?;
                args["index"] = json!(
                    self.positions
                        .get(&n)
                        .copied()
                        .flatten()
                        .context("Include the referenced project row exactly once")?
                );
                None
            }
            _ => None,
        };
        if let Some(kind) = table {
            ensure!(args["id"].is_string(), "Missing {key} identifier");
            self.replace(kind, &mut args["id"])?;
        }
        Ok(())
    }

    // An explicit work stack bounds stack use for deep slide/item JSON.
    // Keyed collections are traversed as values, never as property names.
    pub(super) fn walk(&mut self, value: &mut V) -> Result<()> {
        let mut work = vec![value];
        while let Some(v) = work.pop() {
            self.remaining = self
                .remaining
                .checked_sub(1)
                .context("Too many records in selection")?;
            match v {
                V::Array(items) => work.extend(items),
                V::Object(map) => {
                    if let Some(quick) = map.get_mut("quickAccess").and_then(|q| q.get_mut("tags"))
                    {
                        self.many("tag:show", quick)?;
                    }
                    if let Some(button) = map.get_mut("button") {
                        for field in ["press", "release"] {
                            if let Some(v) = button.get_mut(field) {
                                self.replace("actions", v)?;
                            }
                        }
                    }
                    if let Some(actions) = map.get_mut("actionValues").and_then(V::as_object_mut) {
                        for (name, args) in actions {
                            self.action(name, args)?;
                        }
                    }
                    if let Some(links) = map.get_mut("slideActions").and_then(V::as_array_mut) {
                        for link in links {
                            if !link["triggers"].is_array()
                                && link["actionValues"].is_null()
                                && let Some(id) = link.get_mut("id")
                            {
                                self.replace("actions", id)?;
                            }
                        }
                    }
                    if let Some(v) = map.get_mut("variable").and_then(|v| v.get_mut("id")) {
                        self.replace("variables", v)?;
                    }
                    if let Some(v) = map.get_mut("startShow").and_then(|v| v.get_mut("id")) {
                        self.replace("shows", v)?;
                    }
                    for (field, value) in map.iter_mut() {
                        match field.as_str() {
                            "layouts" | "slides" | "children" | "media" | "actionValues"
                                if value.is_object() =>
                            {
                                work.extend(value.as_object_mut().unwrap().values_mut());
                                continue;
                            }
                            "overlayId" => self.replace("overlays", value)?,
                            "effectId" => self.replace("effects", value)?,
                            "variableId" => self.replace("variables", value)?,
                            "showId" => self.replace("shows", value)?,
                            "customAction" | "actionId" | "triggerAction" => {
                                self.replace("actions", value)?
                            }
                            "template" | "firstSlideTemplate" | "templateId"
                                if value.is_string() =>
                            {
                                self.replace("templates", value)?
                            }
                            "overlays" if value.is_array() => self.many("overlays", value)?,
                            "effects" if value.is_array() => self.many("effects", value)?,
                            "text" if value.is_array() => {
                                self.split_fields(value.as_array_mut().unwrap())?
                            }
                            "value" | "text" | "expression" => {
                                if let V::String(s) = value {
                                    self.dynamic(s)?;
                                }
                            }
                            "src" | "path" | "backgroundImage" | "backgroundPath" => {
                                self.media(string(value), "")?
                            }
                            _ => {}
                        }
                        if value.is_array() || value.is_object() {
                            work.push(value);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
