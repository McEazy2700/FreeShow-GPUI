//! A take keeps an immutable copy of the complete slide. Navigation changes
//! only the visible subset, so edits never leak to the audience mid-reveal.
use crate::show::Cue;
use std::sync::Arc;
#[derive(Clone)]
pub struct Reveal {
    full: Arc<Cue>,
    click: usize,
    step: usize,
    total: usize,
}
impl Reveal {
    pub fn start(full: &Arc<Cue>) -> Option<Self> {
        let click = usize::from(full.layers.iter().any(|l| l.click_reveal));
        let lines = full
            .layers
            .iter()
            .filter(|l| l.line_reveal)
            .map(|l| l.text.split('\n').count())
            .max()
            .unwrap_or(0);
        (click + lines > 0).then(|| Self {
            full: full.clone(),
            click,
            step: 0,
            total: click + lines,
        })
    }
    pub fn progress(&self) -> (usize, usize) {
        (self.step, self.total)
    }
    pub fn move_by(&mut self, delta: i32) -> bool {
        let next = self
            .step
            .saturating_add_signed(delta as isize)
            .min(self.total);
        if next == self.step {
            return false;
        }
        self.step = next;
        true
    }
    pub fn visible(&self) -> Arc<Cue> {
        if self.step == self.total {
            return self.full.clone();
        }
        let mut snapshot = (*self.full).clone();
        let lines = self.step.saturating_sub(self.click);
        let mut layers = Vec::with_capacity(snapshot.layers.len());
        for layer in snapshot.layers.iter() {
            if (layer.click_reveal && self.step == 0) || (layer.line_reveal && lines == 0) {
                continue;
            }
            let mut layer = layer.clone();
            if layer.line_reveal
                && let Some((end, _)) = layer.text.match_indices('\n').nth(lines - 1)
            {
                layer.text.truncate(end);
                layer.rich = layer.rich.prefix(end);
            }
            layers.push(layer);
        }
        snapshot.text = layers
            .iter()
            .filter(|l| l.editable && l.image.is_none())
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        snapshot.layers = Arc::new(layers);
        Arc::new(snapshot)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::Show;
    use serde_json::json;
    #[test]
    fn click_then_lines_in_both_directions() {
        let mut s = Show::new("Talk", &[("Intro", "αβ\nCafé\n第三")]);
        let key = s.cues[0].id.clone();
        let mut title = s.data["slides"][&key]["items"][0].clone();
        title["clickReveal"] = json!(true);
        title["lines"] = json!([{"text":[{"value":"Outline"}]}]);
        s.data["slides"][&key]["items"][0]["lineReveal"] = json!(true);
        s.data["slides"][&key]["items"]
            .as_array_mut()
            .unwrap()
            .insert(0, title);
        s.compile().unwrap();
        let mut r = Reveal::start(&s.cues[0]).unwrap();
        assert_eq!(r.visible().text, "");
        assert!(!r.move_by(-1));
        for text in [
            "Outline",
            "Outline\nαβ",
            "Outline\nαβ\nCafé",
            "Outline\nαβ\nCafé\n第三",
        ] {
            assert!(r.move_by(1));
            assert_eq!(r.visible().text, text);
        }
        assert!(!r.move_by(1));
        assert!(Arc::ptr_eq(&r.visible(), &s.cues[0]));
        assert!(r.move_by(-1));
        assert_eq!(r.visible().text, "Outline\nαβ\nCafé");
        assert!(s.cues[0].text.ends_with("第三"));
    }
}
