//! Read-only confidence monitor. No project types, media references, timer IDs,
//! variables or commands can be serialized as stage layout data.
use super::super::layout::{Item, Kind, Layout, MAX_ITEMS, Rect};
use super::super::sources::Sources;
#[path = "thumbnails.rs"]
mod thumbnails;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    sync::Arc,
    time::{Duration, Instant},
};

const TOTAL: usize = 12_000;
const PER_BOX: usize = 3_000;
const SAMPLE: Duration = Duration::from_millis(250);
const REFRESH: Duration = Duration::from_secs(2);
const EXPIRE: Duration = Duration::from_secs(7);

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BoxText {
    rect: [i32; 4],
    size: u16,
    fg: u32,
    panel: Option<u32>,
    bold: bool,
    fixed: bool,
    align: i8,
    vertical: i8,
    chat: bool,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    preview: Vec<thumbnails::Block>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::stage) struct Frame {
    bg: u32,
    boxes: Vec<BoxText>,
}

pub(in crate::stage) fn supported(item: &Item) -> bool {
    item.visible && !matches!(item.kind, Kind::Output | Kind::Metronome | Kind::Chat)
}

fn safe(text: &str) -> bool {
    // Fail closed for file-like strings even when a path is embedded in a
    // presenter note. A separated slash is used for the slide counter.
    !text.contains('\\')
        && !text
            .split_whitespace()
            .any(|token| token != "/" && token.contains('/'))
        && !text.contains("FS-STAGE1-")
        && !text.chars().any(|c| {
            (c.is_control() && c != '\n')
                || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Frame {
    pub(in crate::stage) fn capture<'a>(
        layout: &'a Layout,
        text: impl Fn(usize, &'a Item) -> Cow<'a, str>,
    ) -> Self {
        let mut budget = TOTAL;
        let mut boxes = Vec::new();
        for (index, item) in layout.items.iter().enumerate() {
            let chat = item.visible && item.kind == Kind::Chat;
            if !chat && !supported(item) {
                continue;
            }
            let mut value = String::new();
            // Chat stays local. In particular the host's "Send to stage"
            // board must never be copied into a frame.
            if !chat && budget != 0 {
                let raw = text(index, item);
                if raw.len() <= 65536 && safe(&raw) {
                    let limit = raw.floor_char_boundary(budget.min(PER_BOX).min(raw.len()));
                    value.push_str(&raw[..limit]);
                    budget -= limit;
                }
            }
            boxes.push(BoxText {
                rect: item.rect.0,
                size: item.size,
                fg: item.fg,
                panel: item.options.panel,
                bold: item.bold,
                fixed: item.options.fixed,
                vertical: item.options.vertical,
                align: match item.align.as_str() {
                    "left" => -1,
                    "right" => 1,
                    _ => 0,
                },
                chat,
                text: value,
                preview: Vec::new(),
            });
        }
        Frame {
            bg: layout.background,
            boxes,
        }
    }

    pub(in crate::stage) fn layout(self) -> Result<(Arc<Layout>, Arc<Sources>)> {
        let mut sources = Sources::default();
        let mut left = thumbnails::LIMIT;
        let mut runs = thumbnails::RUNS;
        ensure!(
            (1..=MAX_ITEMS).contains(&self.boxes.len()),
            "Invalid stage box count"
        );
        let mut budget = TOTAL;
        let mut items = Vec::with_capacity(self.boxes.len());
        for b in self.boxes {
            ensure!(
                b.text.len() <= PER_BOX.min(budget)
                    && safe(&b.text)
                    && (!b.chat || b.text.is_empty()),
                "Invalid stage text"
            );
            budget -= b.text.len();
            let mut item = Item::new(if b.chat { Kind::Chat } else { Kind::Label });
            if !b.preview.is_empty() {
                ensure!(
                    !b.chat && b.preview.len() <= left,
                    "Too many stage thumbnails"
                );
                left -= b.preview.len();
                for block in &b.preview {
                    ensure!(block.runs.len() <= runs, "Too many thumbnail runs");
                    runs -= block.runs.len();
                }
                sources
                    .cues
                    .insert(items.len(), thumbnails::restore(&b.text, &b.preview)?);
                item.kind = Kind::Current;
                item.options.keep_style = true;
                item.options.media = false;
            } else {
                item.label = b.text;
            }
            item.rect = Rect(b.rect);
            item.size = b.size;
            item.fg = b.fg;
            item.options.panel = b.panel;
            item.options.fixed = b.fixed;
            item.options.vertical = b.vertical;
            item.bold = b.bold;
            item.align = match b.align {
                -1 => "left",
                0 => "center",
                1 => "right",
                _ => bail!("Invalid stage alignment"),
            }
            .to_owned();
            items.push(item);
        }
        let layout = Layout {
            name: "Linked stage".to_owned(),
            background: self.bg,
            labels: Default::default(),
            items,
        };
        layout.validate()?;
        Ok((Arc::new(layout), Arc::new(sources)))
    }
}

#[derive(Serialize, Deserialize)]
pub(in crate::stage) enum Signal {
    Offer(u32),
    Accept(u32),
    Stop(u32),
    View(u32, Frame),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Review,
    Offer,
    Follow,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::stage) enum Mode {
    Chat,
    Review,
    Offered,
    Active,
}

pub(in crate::stage) struct Mirror {
    pub host: bool,
    pub mode: Mode,
    generation: u32,
    next: Instant,
    refreshed: Instant,
    previous: Option<Frame>,
    pub sources: Arc<Sources>,
    pub received: Option<Arc<Layout>>,
}
impl Mirror {
    pub(super) fn new(host: bool) -> Self {
        Self {
            host,
            mode: Mode::Chat,
            generation: 0,
            next: Instant::now(),
            refreshed: Instant::now(),
            previous: None,
            sources: Default::default(),
            received: None,
        }
    }
    fn reset(&mut self) {
        self.mode = Mode::Chat;
        self.previous = None;
        self.sources = Default::default();
        self.received = None;
    }
    pub(super) fn choose(&mut self, choice: Choice) -> Result<Option<Signal>> {
        match (self.host, self.mode, choice) {
            (true, Mode::Chat, Choice::Review) => {
                self.mode = Mode::Review;
                Ok(None)
            }
            (true, Mode::Review, Choice::Offer) => {
                self.generation = self
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| anyhow::anyhow!("Start a new link"))?;
                self.mode = Mode::Offered;
                Ok(Some(Signal::Offer(self.generation)))
            }
            (false, Mode::Offered, Choice::Follow) => {
                self.mode = Mode::Active;
                self.refreshed = Instant::now();
                Ok(Some(Signal::Accept(self.generation)))
            }
            (_, Mode::Review, Choice::Stop) => {
                self.reset();
                Ok(None)
            }
            (_, Mode::Active | Mode::Offered, Choice::Stop) => {
                self.reset();
                Ok(Some(Signal::Stop(self.generation)))
            }
            _ => bail!("Stage sharing state changed"),
        }
    }
    pub(super) fn receive(&mut self, signal: Signal) -> Result<()> {
        match signal {
            Signal::Offer(n) if !self.host && self.mode == Mode::Chat && n > self.generation => {
                self.generation = n;
                self.mode = Mode::Offered;
            }
            Signal::Accept(n)
                if self.host && n == self.generation && self.mode == Mode::Offered =>
            {
                self.mode = Mode::Active;
                self.next = Instant::now();
            }
            Signal::View(n, frame)
                if !self.host && n == self.generation && self.mode == Mode::Active =>
            {
                let (layout, sources) = frame.layout()?;
                self.sources = sources;
                self.received = Some(layout);
                self.refreshed = Instant::now();
            }
            Signal::Stop(n)
                if n == self.generation && matches!(self.mode, Mode::Offered | Mode::Active) =>
            {
                self.reset()
            }
            // A local Stop can race an acknowledgement or an in-flight frame.
            Signal::Accept(n) | Signal::View(n, _) | Signal::Stop(n)
                if n > 0
                    && (n < self.generation
                        || (n == self.generation
                            && matches!(self.mode, Mode::Chat | Mode::Review))) => {}
            _ => bail!("Unexpected stage message"),
        }
        Ok(())
    }
    pub(in crate::stage) fn due(&self, now: Instant) -> bool {
        self.host && self.mode == Mode::Active && now >= self.next
    }
    pub(super) fn expired(&self, now: Instant) -> bool {
        !self.host
            && self.mode == Mode::Active
            && now.saturating_duration_since(self.refreshed) >= EXPIRE
    }
    pub(super) fn prepare(&mut self, now: Instant, frame: Frame) -> Result<Option<Signal>> {
        ensure!(self.due(now), "Stage sharing is not active");
        self.next = now + SAMPLE;
        if self.previous.as_ref() == Some(&frame)
            && now.saturating_duration_since(self.refreshed) < REFRESH
        {
            return Ok(None);
        }
        self.refreshed = now;
        self.previous = Some(frame.clone());
        Ok(Some(Signal::View(self.generation, frame)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Frame {
        Frame::capture(&Layout::default(), |_, _| Cow::Borrowed("Cue"))
    }

    #[test]
    fn only_visible_text_and_geometry_cross_the_link() {
        let mut layout = Layout::default();
        layout.name = "Private layout name".into();
        let mut hidden = Item::new(Kind::Notes);
        hidden.visible = false;
        let mut text = Item::new(Kind::Label);
        text.label = "{slide_notes}".into();
        text.options.panel = Some(0x111122);
        text.options.clock = serde_json::json!({"credentials":"secret"});
        text.timer = Some("private-id".into());
        layout.items = vec![hidden, Item::new(Kind::Output), Item::new(Kind::Chat), text];
        let frame = Frame::capture(&layout, |i, _| {
            assert_eq!(i, 3, "Read hidden, media or chat text");
            Cow::Borrowed("{slide_notes} is literal")
        });
        let bytes = serde_json::to_string(&frame).unwrap();
        for secret in ["private-id", "Private layout name", "secret", "credentials"] {
            assert!(!bytes.contains(secret));
        }
        let (scene, _) = frame.layout().unwrap();
        assert_eq!(scene.items.len(), 2);
        assert_eq!(scene.items[0].kind, Kind::Chat);
        assert!(scene.items[0].label.is_empty());
        assert_eq!(scene.items[1].kind, Kind::Label);
        assert_eq!(scene.items[1].label, "{slide_notes} is literal");
        assert_eq!(scene.items[1].options.panel, Some(0x111122));
        assert!(!scene.has_output());
    }

    #[test]
    fn reject_paths_controls_untrusted_styles_and_oversized_frames() {
        for text in [
            r"C:\private\name",
            "file:///etc/user",
            "Intro /home/file",
            "../tmp",
            "https://host/name",
            "FS-STAGE1-test",
            "a\u{202e}b",
        ] {
            let frame = Frame::capture(&Layout::default(), |_, _| Cow::Borrowed(text));
            assert!(frame.boxes.iter().all(|b| b.text.is_empty()));
        }
        assert!(safe("1 / 20\nWelcome"));
        let mut frame = scene();
        frame.boxes[0].rect = [-1, 0, 2, 3];
        assert!(frame.layout().is_err());
        let mut frame = scene();
        frame.boxes[0].chat = true;
        assert!(frame.layout().is_err());
        let mut frame = scene();
        frame.boxes[0].text = "a".repeat(PER_BOX + 1);
        assert!(frame.layout().is_err());
        let mut frame = scene();
        frame.boxes.resize(MAX_ITEMS + 1, frame.boxes[0].clone());
        assert!(frame.layout().is_err());
        let layout = Layout {
            items: vec![Item::new(Kind::Label); MAX_ITEMS],
            ..Default::default()
        };
        let frame = Frame::capture(&layout, |_, _| Cow::Owned("👋".repeat(8192)));
        assert!(frame.boxes.iter().map(|b| b.text.len()).sum::<usize>() <= TOTAL);
        assert!(frame.layout().is_ok());
    }

    #[test]
    fn refusal_stale_accept_and_late_frames_never_activate_a_view() {
        let mut host = Mirror::new(true);
        let mut guest = Mirror::new(false);
        assert!(host.choose(Choice::Offer).is_err());
        assert!(host.receive(Signal::Accept(0)).is_err());
        assert!(guest.choose(Choice::Follow).is_err());
        assert!(guest.choose(Choice::Review).is_err());
        assert!(guest.receive(Signal::View(1, scene())).is_err());
        host.choose(Choice::Review).unwrap();
        guest
            .receive(host.choose(Choice::Offer).unwrap().unwrap())
            .unwrap();
        assert!(guest.receive(Signal::View(1, scene())).is_err());
        let late = guest.choose(Choice::Follow).unwrap().unwrap();
        guest
            .receive(host.choose(Choice::Stop).unwrap().unwrap())
            .unwrap();
        host.receive(late).unwrap();
        assert!(!host.due(Instant::now()));
        guest.receive(Signal::View(1, scene())).unwrap();
        assert!(guest.received.is_none());
        host.choose(Choice::Review).unwrap();
        guest
            .receive(host.choose(Choice::Offer).unwrap().unwrap())
            .unwrap();
        host.receive(Signal::Accept(1)).unwrap();
        assert!(!host.due(Instant::now()));
        host.receive(guest.choose(Choice::Follow).unwrap().unwrap())
            .unwrap();
        let now = Instant::now();
        let frame = host.prepare(now, scene()).unwrap().unwrap();
        guest.receive(frame).unwrap();
        assert!(guest.received.is_some());
        assert!(!host.due(now));
        assert!(host.prepare(now + SAMPLE, scene()).unwrap().is_none());
        assert!(host.prepare(now + REFRESH, scene()).unwrap().is_some());
        assert!(guest.expired(Instant::now() + EXPIRE));
        host.receive(guest.choose(Choice::Stop).unwrap().unwrap())
            .unwrap();
        assert!(guest.received.is_none());
        assert!(!host.due(now + EXPIRE));
    }
}
