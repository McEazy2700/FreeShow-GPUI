//! Extract only the plain booleans the native presenter understands.
//! The original special object contains unrelated integration preferences.
use super::V;
use crate::views::Preferences;
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(in crate::catalog) struct General {
    colors: Option<bool>,
    labels: Option<bool>,
    numbers: Option<bool>,
    letters: Option<bool>,
    next: Option<bool>,
}

impl General {
    pub(super) fn read(raw: &V) -> Self {
        let s = &raw["special"];
        Self {
            colors: raw["fullColors"].as_bool(),
            labels: raw["labelsDisabled"].as_bool(),
            numbers: s["numberKeys"].as_bool(),
            letters: s["autoLetterShortcut"].as_bool(),
            next: s["nextItemOnLastSlide"].as_bool(),
        }
    }
    pub(super) fn summary(&self) -> String {
        [
            ("Full colors", self.colors),
            ("Hide labels", self.labels),
            ("Slide numbers", self.numbers),
            ("First letter", self.letters),
            ("Next project item", self.next),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|enabled| format!("{k} {}", if enabled { "on" } else { "off" })))
        .collect::<Vec<_>>()
        .join("  ·  ")
    }
    pub(super) fn apply(&self, prefs: &mut Preferences) {
        for (change, field) in [
            (self.colors, &mut prefs.full_colors),
            (self.labels, &mut prefs.labels_disabled),
            (self.numbers, &mut prefs.number_keys),
            (self.letters, &mut prefs.auto_letter_shortcut),
            (self.next, &mut prefs.next_item),
        ] {
            if let Some(value) = change {
                *field = value;
            }
        }
    }
}

pub(super) fn sanitize(doc: &mut V) {
    if let Some(root) = doc.as_object_mut() {
        root.retain(|k, v| match k.as_str() {
            "fullColors" | "labelsDisabled" => v.is_boolean(),
            "special" => {
                if let Some(map) = v.as_object_mut() {
                    map.retain(|key, value| {
                        matches!(
                            key.as_str(),
                            "numberKeys" | "autoLetterShortcut" | "nextItemOnLastSlide"
                        ) && value.is_boolean()
                    });
                    !map.is_empty()
                } else {
                    false
                }
            }
            _ => true,
        });
    }
}
