//! Expose only the public text and a random reference to the OS clipboard.
//! Notes, styles and local paths stay in memory in this operator process.
use crate::show::{Cue, Show, id};
use anyhow::{Result, ensure};
use gpui::ClipboardItem;
use serde_json::{Value, json};

pub struct Slide {
    token: String,
    text: String,
    data: Value,
    layout: Value,
    media: Vec<(String, Value)>,
}
impl Slide {
    pub fn from_cue(s: &Show, c: &Cue) -> Self {
        let mut data = s.data["slides"][&c.id].clone();
        // A pasted slide is an independent group. Never bring a shortcut,
        // MIDI send, or timed action across from another presentation.
        data["children"] = json!([]);
        data["group"] = json!(c.group);
        let options = s.options(c);
        let mut layout = json!({});
        for key in ["transition", "mediaTransition", "background", "audio"] {
            if let Some(v) = options.get(key) {
                layout[key] = v.clone();
            }
        }
        let mut media = Vec::new();
        let mut copy = |v: &mut Value| {
            if let Some(key) = v.as_str()
                && let Some(asset) = s.data["media"].get(key).filter(|a| a.is_object())
            {
                let next = id();
                media.push((next.clone(), asset.clone()));
                *v = Value::String(next);
            } else if v.is_string() {
                *v = Value::Null;
            }
        };
        if let Some(bg) = layout.get_mut("background") {
            copy(bg);
        }
        if let Some(audio) = layout.get_mut("audio").and_then(Value::as_array_mut) {
            for track in audio.iter_mut() {
                copy(track);
            }
            audio.retain(Value::is_string);
        }
        Self {
            token: id(),
            text: c.text.to_string(),
            data,
            layout,
            media,
        }
    }
    pub fn item(&self) -> ClipboardItem {
        ClipboardItem::new_string_with_metadata(self.text.clone(), self.token.clone())
    }
    pub fn paste(
        s: &mut Show,
        c: &Cue,
        internal: Option<&Self>,
        item: ClipboardItem,
    ) -> Result<usize> {
        let index = c.index + 1;
        let selected = s.cues.iter().take_while(|x| x.index < index).count();
        let text = item.text().unwrap_or_default();
        if let Some(own) = internal.filter(|p| item.metadata() == Some(&p.token) && text == p.text)
        {
            let key = id();
            s.data["slides"][&key] = own.data.clone();
            let mut layout = own.layout.clone();
            layout["id"] = Value::String(key);
            ensure!(
                own.media.is_empty() || s.data["media"].is_null() || s.data["media"].is_object(),
                "Invalid media library"
            );
            for (k, v) in &own.media {
                s.data["media"][k] = v.clone();
            }
            s.order().insert(index, layout);
        } else {
            ensure!(
                !text.trim().is_empty(),
                "Copy a slide or text before pasting"
            );
            ensure!(
                text.len() <= 256 * 1024 && text.lines().count() <= 2048,
                "Use File → Import for longer texts"
            );
            s.append("Verse", &text.replace("\r\n", "\n").replace('\r', "\n"));
            let added = s.order().pop().unwrap();
            s.order().insert(index, added);
        }
        Ok(selected)
    }
    pub fn can_cut(s: &Show, c: &Cue) -> Result<()> {
        ensure!(
            !c.child,
            "Duplicate a child as a separate group before cutting"
        );
        ensure!(
            s.data["slides"][&c.id]["children"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "Cut applies to a single slide. Use drag and drop for groups."
        );
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_moves_styling_and_assets_between_shows_without_exposing_notes() {
        let mut source = Show::new("First", &[("Intro", "Hello")]);
        let cue = source.cues[0].clone();
        source.data["slides"][&cue.id]["notes"] = json!("private");
        source.data["media"]["a"] = json!({"path":"frame.png"});
        source.order()[0]["background"] = json!("a");
        source.order()[0]["actions"] = json!({"clearOverlays":true});
        let copy = Slide::from_cue(&source, &cue);
        let item = copy.item();
        assert_eq!(item.text().as_deref(), Some("Hello"));
        assert!(!item.metadata().unwrap().contains("private"));
        let mut s = Show::new("Second", &[("A", "first"), ("B", "last")]);
        s.data["media"]["a"] = json!({"path":"other.png"});
        let c = s.cues[0].clone();
        let selected = Slide::paste(&mut s, &c, Some(&copy), item).unwrap();
        s.compile().unwrap();
        assert_eq!(selected, 1);
        assert_eq!(s.cues[1].notes, "private");
        assert_eq!(s.cues[1].text, "Hello");
        assert!(s.order()[1].get("actions").is_none());
        let media = s.order()[1]["background"].as_str().unwrap().to_owned();
        assert_eq!(s.data["media"][media]["path"], "frame.png");
        assert_eq!(s.data["media"]["a"]["path"], "other.png");
        assert_eq!(s.cues[2].text, "last");
    }
    #[test]
    fn foreign_clipboard_data_is_plain_text() {
        let mut s = Show::new("Second", &[("A", "first")]);
        let c = s.cues[0].clone();
        let item = ClipboardItem::new_string_with_metadata(
            "Two\r\nlines".into(),
            "{\"actions\":true}".into(),
        );
        Slide::paste(&mut s, &c, None, item).unwrap();
        s.compile().unwrap();
        assert_eq!(s.cues[1].text, "Two\nlines");
        assert!(Slide::paste(&mut s, &c, None, ClipboardItem::new_string(" ".into())).is_err());
    }
}
