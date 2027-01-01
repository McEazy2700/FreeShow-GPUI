//! Presentation casing follows variable expansion and click reveal. Source
//! text, chord positions, search keys and UTF-16 editor offsets stay intact.
use super::{Layer, Rich, TextRun, css};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Case {
    #[default]
    Original,
    Upper,
    Lower,
    Word,
    Line,
}
impl Case {
    pub(super) fn read(style: &str, inherited: Self) -> Self {
        match css(style, "text-transform") {
            Some("uppercase") => Self::Upper,
            Some("lowercase") => Self::Lower,
            Some("capitalize") => Self::Word,
            Some("capitalize-line") => Self::Line,
            Some("none") => Self::Original,
            _ => inherited,
        }
    }
}

#[derive(Debug)]
pub(super) struct Plan {
    pub(super) cases: Vec<Case>,
    rendered: OnceLock<(String, Arc<Vec<TextRun>>)>,
}
impl Plan {
    pub(super) fn new(cases: Vec<Case>) -> Option<Arc<Self>> {
        cases.iter().any(|v| *v != Case::Original).then(|| {
            Arc::new(Self {
                cases,
                rendered: OnceLock::new(),
            })
        })
    }
    fn project(&self, layer: &Layer) -> (String, Arc<Vec<TextRun>>) {
        let mut runs = layer.rich.runs.as_ref().clone();
        let mut input = layer.text.as_str();
        let mut text = String::with_capacity(input.len());
        let (mut word, mut line) = (true, true);
        for (run, case) in runs.iter_mut().zip(&self.cases) {
            let Some((part, rest)) = input.split_at_checked(run.len) else {
                return (layer.text.clone(), layer.rich.runs.clone());
            };
            input = rest;
            let before = text.len();
            for ch in part.chars() {
                match case {
                    Case::Upper => text.extend(ch.to_uppercase()),
                    Case::Lower => text.extend(ch.to_lowercase()),
                    Case::Word if word => text.extend(ch.to_uppercase()),
                    Case::Line if line => text.extend(ch.to_uppercase()),
                    _ => text.push(ch),
                }
                if ch == '\n' {
                    line = true;
                }
                if ch.is_whitespace() {
                    word = true;
                } else if ch.is_alphanumeric() {
                    word = false;
                    line = false;
                }
            }
            run.len = text.len() - before;
        }
        if !input.is_empty() {
            return (layer.text.clone(), layer.rich.runs.clone());
        }
        (text, Arc::new(runs))
    }
}
impl Layer {
    pub(crate) fn display_case(&self) -> Option<Layer> {
        let plan = self.rich.casing.as_ref()?;
        let (text, runs) = plan.rendered.get_or_init(|| plan.project(self));
        let mut display = self.clone();
        display.text.clone_from(text);
        display.rich = Rich {
            casing: None,
            runs: runs.clone(),
            ..self.rich.clone()
        };
        Some(display)
    }
}
#[cfg(test)]
mod tests {
    use crate::show::{Layer, make_item};
    use serde_json::json;
    #[test]
    fn expansion_and_reveal_keep_the_original_offsets() {
        let mut doc = make_item("");
        doc["lines"][0]["text"] = json!([
            {"value":"{city}","style":"text-transform:uppercase;"},
            {"value":" 🌍 OK","style":"text-transform:lowercase;font-size:70px;"}
        ]);
        let mut l = Layer::read(0, &doc);
        (l.text, l.rich) = l.rich.substitute(&l.text, &[(0..6, "Straße".into())]);
        let rendered = l.display_case().unwrap();
        assert_eq!(l.text, "Straße 🌍 OK");
        assert_eq!(rendered.text, "STRASSE 🌍 ok");
        let mut rest = rendered.text.as_str();
        for r in rendered.rich.animation_runs() {
            rest = &rest[r.len..]
        }
        assert!(rest.is_empty());
        assert!(rendered.display_case().is_none());
        l.text.truncate(6);
        l.rich = l.rich.prefix(6);
        assert_eq!(l.display_case().unwrap().text, "STRASS");
    }
    #[test]
    fn formatting_boundary_is_not_a_word_boundary() {
        let mut doc = make_item("");
        doc["style"] = json!("text-transform:capitalize;");
        doc["lines"] = json!([
            {"text":[{"value":"  “t"},{"value":"wo words”"},{"value":" no","style":"text-transform:none;"}]},
            {"text":[{"value":"  éclair and tea","style":"text-transform:capitalize-line;"}]}
        ]);
        let layer = Layer::read(0, &doc);
        assert_eq!(
            layer.display_case().unwrap().text,
            "  “Two Words” no\n  Éclair and tea"
        );
        assert!(Layer::read(0, &make_item("plain")).display_case().is_none());
    }
}
