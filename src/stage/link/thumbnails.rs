//! A miniature is a partition of the exact already-approved UTF-8 field.
//! Metadata has no strings, font names, project identifiers or executable types.
use super::{Frame, Kind, Layout, Sources, supported};
use crate::{Cue, Layer};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(super) const LIMIT: usize = 32;
pub(super) const RUNS: usize = 96;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Block {
    bytes: u16,
    // (byte count, RGB, weight, italic). Never accept raw CSS or a font name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) runs: Vec<(u16, u32, u16, bool)>,
    rect: [u16; 4],
    size: u16,
    fg: u32,
    bold: bool,
    italic: bool,
    align: i8,
    vertical: i8,
}
impl Block {
    fn valid(&self) -> bool {
        let [x, y, w, h] = self.rect.map(u32::from);
        self.bytes > 0
            && w > 0
            && h > 0
            && x + w <= 1920
            && y + h <= 1080
            && (12..=400).contains(&self.size)
            && self.fg <= 0xffffff
            && (-1..=1).contains(&self.align)
            && (-1..=1).contains(&self.vertical)
    }
    fn capture(l: &Layer) -> Option<Self> {
        if !l.editable
            || l.image.is_some()
            || l.crop.is_some()
            || l.widget.is_some()
            || l.camera.is_some()
            || l.video.is_some()
            || l.button.is_some()
            || l.timing.is_some()
            || l.scrolling.is_some()
            || l.click_reveal
            || l.line_reveal
            || l.panel.as_ref().is_some_and(|p| p.opacity < 1.)
            || l.rich.animation_runs().iter().any(|r| r.color.a < 1.)
            || !l.bounds.iter().all(|n| n.is_finite() && *n >= 0.)
            || l.bounds[0] + l.bounds[2] > 1920.
            || l.bounds[1] + l.bounds[3] > 1080.
        {
            return None;
        }
        let mut runs = Vec::new();
        let spans = l.rich.animation_runs();
        if spans.len() > 1 && spans.len() <= RUNS {
            let mut remaining = l.text.as_str();
            for r in spans {
                let Some((_, rest)) = remaining.split_at_checked(r.len) else {
                    return None;
                };
                remaining = rest;
                if r.len == 0 || !(100.0..=900.0).contains(&r.font.weight.0) {
                    return None;
                }
                let c = r.color.to_rgb();
                let channel = |x: f32| (x * 255.).round() as u32;
                let ink = channel(c.r) << 16 | channel(c.g) << 8 | channel(c.b);
                runs.push((
                    r.len.try_into().ok()?,
                    ink,
                    r.font.weight.0 as u16,
                    r.font.style == gpui::FontStyle::Italic,
                ));
            }
            if !remaining.is_empty() {
                return None;
            }
        }
        let b = Self {
            runs,
            bytes: l.text.len().try_into().ok()?,
            rect: l.bounds.map(|v| v.round() as u16),
            size: l.size.round() as u16,
            fg: l.fg,
            bold: l.bold,
            italic: l.italic,
            align: match l.align.as_str() {
                "left" => -1,
                "right" => 1,
                _ => 0,
            },
            vertical: match l.vertical.as_str() {
                "flex-start" => -1,
                "flex-end" => 1,
                _ => 0,
            },
        };
        b.valid().then_some(b)
    }
}
fn capture(cue: &Cue, approved: &str) -> Option<Vec<Block>> {
    if cue.disabled || cue.text.as_ref() != approved || cue.layers.len() > 256 {
        return None;
    }
    let mut blocks = Vec::new();
    let mut remaining = approved;
    for layer in cue.layers.iter().filter(|l| !l.text.is_empty()) {
        if blocks.len() >= LIMIT {
            return None;
        }
        if !blocks.is_empty() {
            remaining = remaining.strip_prefix('\n')?;
        }
        remaining = remaining.strip_prefix(layer.text.as_str())?;
        blocks.push(Block::capture(layer)?);
    }
    remaining.is_empty().then_some(blocks)
}

impl Frame {
    pub(in crate::stage) fn with_previews(mut self, layout: &Layout, sources: &Sources) -> Self {
        let mut left = LIMIT;
        let mut available = RUNS;
        let visible = layout
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| supported(it) || it.visible && it.kind == Kind::Chat);
        for ((i, it), b) in visible.zip(&mut self.boxes) {
            if !matches!(it.kind, Kind::Current | Kind::Next)
                || !it.options.keep_style
                || it.chords.enabled
                || b.text.is_empty()
            {
                continue;
            }
            match sources.cues.get(&i).and_then(|c| capture(c, &b.text)) {
                Some(mut blocks) if blocks.len() <= left => {
                    for b in &mut blocks {
                        if b.runs.len() > available {
                            b.runs.clear()
                        }
                        available -= b.runs.len();
                    }
                    left -= blocks.len();
                    b.preview = blocks;
                }
                // Never turn a hidden, clipped, or timed layer into plain text.
                _ => b.text.clear(),
            }
        }
        self
    }
}

pub(super) fn restore(text: &str, blocks: &[Block]) -> Result<Arc<Cue>> {
    ensure!(
        (1..=LIMIT).contains(&blocks.len()),
        "Invalid thumbnail count"
    );
    let mut layers = Vec::with_capacity(blocks.len());
    let mut remaining = text;
    for (i, b) in blocks.iter().enumerate() {
        ensure!(b.valid(), "Invalid thumbnail style");
        if i > 0 {
            ensure!(remaining.starts_with('\n'), "Invalid thumbnail separator");
            remaining = &remaining[1..];
        }
        let Some((content, rest)) = remaining.split_at_checked(b.bytes as usize) else {
            anyhow::bail!("Invalid thumbnail span")
        };
        remaining = rest;
        let mut l = Layer::blank(i);
        l.text = content.to_owned();
        l.bounds = b.rect.map(f32::from);
        l.size = f32::from(b.size);
        l.fg = b.fg;
        l.bold = b.bold;
        l.italic = b.italic;
        l.align = ["left", "center", "right"][(b.align + 1) as usize].to_string();
        l.vertical = ["flex-start", "center", "flex-end"][(b.vertical + 1) as usize].to_string();
        l.rich = if b.runs.is_empty() {
            crate::rich::Rich::plain(&l)
        } else {
            let mut spans = Vec::new();
            let mut tail = content;
            for &(bytes, fg, weight, italic) in &b.runs {
                ensure!(
                    bytes > 0 && fg <= 0xffffff && (100..=900).contains(&weight),
                    "Invalid thumbnail run"
                );
                let Some((value, rest)) = tail.split_at_checked(bytes as usize) else {
                    anyhow::bail!("Invalid thumbnail run length")
                };
                tail = rest;
                let style = if italic { "italic" } else { "normal" };
                let style = format!("color:#{fg:06x};font-weight:{weight};font-style:{style};");
                spans.push(serde_json::json!({"value":value,"style":style}));
            }
            ensure!(tail.is_empty(), "Incomplete thumbnail runs");
            crate::rich::Rich::parse(&l, &serde_json::json!({"lines":[{"text":spans}]}))
        };
        layers.push(l);
    }
    ensure!(remaining.is_empty(), "Incomplete thumbnail spans");
    Ok(Arc::new(Cue {
        id: String::new(),
        group: String::new(),
        index: 0,
        child: false,
        accent: 0,
        notes: "".into(),
        text: text.to_owned().into(),
        bg: String::new(),
        layers: Arc::new(layers),
        image: None,
        motion: None,
        adjustment: None,
        disabled: false,
        delay: 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::super::{Choice, Mirror, Signal};
    use super::*;
    use crate::stage::layout::Item;
    use std::borrow::Cow;

    fn fixture() -> Cue {
        let a = Block {
            rect: [75, 25, 1010, 335],
            fg: 0x2356ff,
            bytes: 5,
            size: 154,
            align: 1,
            vertical: -1,
            bold: false,
            italic: true,
            runs: vec![(2, 0x2356ff, 400, true), (3, 0xfc4412, 700, false)],
        };
        let b = Block {
            rect: [68, 508, 1092, 420],
            bytes: 4,
            runs: vec![],
            ..a.clone()
        };
        let mut cue = (*restore("éast\nwest", &[a, b]).unwrap()).clone();
        cue.image = Some("/private/path.jpg".into());
        cue.notes = "private notes".into();
        cue.id = "private id".into();
        Arc::make_mut(&mut cue.layers)[0].family = Some("private font".into());
        cue
    }
    fn transmit(cue: Cue) -> Frame {
        let mut current = Item::new(Kind::Current);
        current.options.keep_style = true;
        current.options.media = true;
        let mut next = current.clone();
        next.kind = Kind::Next;
        let mut hidden = current.clone();
        hidden.visible = false;
        let layout = Layout {
            items: vec![hidden, current, Item::new(Kind::Output), next],
            ..Default::default()
        };
        let mut sources = Sources::default();
        let c = Arc::new(cue);
        sources.cues.insert(1, c.clone());
        sources.cues.insert(3, c.clone());
        Frame::capture(&layout, |_, _| Cow::Owned(c.text.to_string()))
            .with_previews(&layout, &sources)
    }
    #[test]
    fn miniature_preserves_native_geometry_and_inline_ink_without_project_metadata() {
        let frame = transmit(fixture());
        let bytes = serde_json::to_string(&frame).unwrap();
        assert!(!bytes.contains("private"));
        assert_eq!(bytes.matches("éast").count(), 2);
        let mut guest = Mirror::new(false);
        guest.receive(Signal::Offer(1)).unwrap();
        let signal = || Signal::View(1, serde_json::from_str(&bytes).unwrap());
        assert!(guest.receive(signal()).is_err());
        guest.choose(Choice::Follow).unwrap();
        guest.receive(signal()).unwrap();
        let layout = guest.received.as_ref().unwrap();
        assert!(!layout.has_output());
        assert_eq!(layout.items.len(), 2);
        for (i, item) in layout.items.iter().enumerate() {
            assert!(item.options.keep_style && !item.options.media);
            let c = &guest.sources.cues[&i];
            assert!(c.image.is_none() && c.notes.is_empty() && c.id.is_empty());
            assert_eq!(c.layers[1].text, "west");
            let first = &c.layers[0];
            assert_eq!(first.bounds, [75., 25., 1010., 335.]);
            assert_eq!(first.size, 154.);
            assert_eq!(first.align, "right");
            assert!(first.family.is_none() && first.italic);
            let runs = first.rich.animation_runs();
            assert_eq!(runs.len(), 2);
            assert_eq!(runs[1].font.weight.0, 700.);
            assert!(runs[1].color.to_rgb().r > 0.95);
        }
        guest.choose(Choice::Stop).unwrap();
        guest.receive(signal()).unwrap();
        assert!(guest.received.is_none() && guest.sources.cues.is_empty());
    }
    #[test]
    fn never_flatten_hidden_dynamic_or_unapproved_text() {
        for edit in [
            (|l: &mut Layer| l.click_reveal = true) as fn(&mut Layer),
            |l| l.line_reveal = true,
            |l| l.bounds[0] = -20.,
            |l| l.text.push_str("extra"),
            |l| l.image = Some("image.png".into()),
        ] {
            let mut c = fixture();
            edit(&mut Arc::make_mut(&mut c.layers)[0]);
            assert!(
                transmit(c)
                    .boxes
                    .iter()
                    .all(|b| b.text.is_empty() && b.preview.is_empty())
            );
        }
        let mut c = fixture();
        c.disabled = true;
        assert!(transmit(c).boxes.iter().all(|b| b.text.is_empty()));
    }
    #[test]
    fn thumbnail_spans_are_complete_contiguous_bounded_utf8() {
        for edit in [
            (|b: &mut Block| b.bytes = 1) as fn(&mut Block),
            |b| b.bytes = 6,
            |b| b.rect[2] = 65535,
            |b| b.align = 127,
            |b| b.runs[0].0 = 1,
            |b| b.runs[0].1 = u32::MAX,
            |b| b.runs[1].2 = 999,
            |b| b.runs.truncate(1),
            |b| b.runs = vec![(1, 0, 400, false); RUNS + 1],
        ] {
            let mut f = transmit(fixture());
            edit(&mut f.boxes[0].preview[0]);
            assert!(f.layout().is_err());
        }
    }
}
