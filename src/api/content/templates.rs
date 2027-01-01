//! Adapter inside templates::document. A remote caller may select a loaded
//! visual preset by ID. Paths, media decorations and item lists stay local.
use super::{super::Library, Template};
use crate::{Show, V, json, string};
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

impl Template {
    fn api_id(&self) -> Option<&str> {
        let id = self.raw["template"]["id"].as_str()?;
        (!id.is_empty()
            && id.trim() == id
            && id.len() <= 256
            && !id.contains(['/', '\\'])
            && !id.chars().any(char::is_control))
        .then_some(id)
    }
    fn api_visual(&self) -> bool {
        let raw = &self.raw["template"];
        let settings = &raw["settings"];
        let clean = |s: &str| s.len() <= 8192 && !s.to_ascii_lowercase().contains("url(");
        if !string(&settings["backgroundPath"]).is_empty()
            || !clean(string(&settings["backgroundColor"]))
        {
            return false;
        }
        raw["items"].as_array().is_some_and(|items| {
            items.iter().all(|item| {
                item.get("src").is_none()
                    && item.get("list").is_none()
                    && super::BOX.iter().all(|key| {
                        item.get(*key).is_none_or(|v| {
                            v.is_null()
                                || v.is_boolean()
                                || v.is_number()
                                || v.as_str().is_some_and(clean)
                        })
                    })
                    && item["lines"].as_array().is_some_and(|lines| {
                        lines.iter().all(|line| {
                            clean(string(&line["align"]))
                                && line["text"].as_array().is_some_and(|runs| {
                                    runs.iter().all(|run| clean(string(&run["style"])))
                                })
                        })
                    })
            })
        })
    }
}
impl Library {
    fn available(&self) -> Result<HashMap<&str, Option<&Template>>> {
        ensure!(
            self.loaded && !self.busy,
            "Wait for the local template library"
        );
        let mut by_id = HashMap::new();
        for card in &self.cards {
            if let Some(id) = card.style.api_id() {
                by_id
                    .entry(id)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(card.style.as_ref()));
            }
        }
        Ok(by_id)
    }
    pub(crate) fn api_templates(&self) -> Result<V> {
        let mut rows = self
            .available()?
            .into_iter()
            .filter_map(|(id, item)| {
                let template = item?;
                Some(json!({"id":id,"name":template.name(),"canApply":template.api_visual()}))
            })
            .collect::<Vec<_>>();
        ensure!(rows.len() <= 512, "Too many templates for the local API");
        rows.sort_by(|a, b| {
            string(&a["name"])
                .cmp(string(&b["name"]))
                .then_with(|| string(&a["id"]).cmp(string(&b["id"])))
        });
        Ok(V::Array(rows))
    }
    pub(crate) fn apply_api_template(&self, id: &str, show: &Show) -> Result<Show> {
        let available = self.available()?;
        let template = available
            .get(id)
            .copied()
            .flatten()
            .context("Unknown or ambiguous template")?;
        ensure!(
            template.api_visual(),
            "Apply templates containing media or lists at the operator desk"
        );
        template.apply(show, None)
    }
    #[cfg(test)]
    pub(crate) fn add_content_fixture(&mut self, data: V) {
        self.cards.push(Template::parse(data).unwrap().into());
        self.loaded = true;
    }
}
