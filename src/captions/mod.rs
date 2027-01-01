//! Only operator-approved plain text is exposed to the renderer. A sidecar is
//! bound to one running decoder. Files are never inferred from media paths.
mod edit;
mod item;
mod speech;
pub(crate) use speech::SpeechRequest;
#[cfg(test)]
mod tests;
mod track;
mod view;
#[cfg(test)]
mod winrt;

use crate::{Desk, Field, field, widget::Widget};
pub(crate) use edit::{Change, apply};
use gpui::{App, Context, Global, Subscription, Window};
use gpui_component::input::InputEvent;
pub(crate) use item::Caption;
use std::{
    sync::{Arc, Weak},
    time::Instant,
};
use track::Track;

#[derive(Default, Clone, PartialEq)]
struct Display {
    text: Option<Arc<str>>,
    age: u8,
}
impl Global for Display {}
impl Display {
    fn visible(&self, seconds: u8) -> Option<Arc<str>> {
        self.text.clone().filter(|_| self.age < seconds)
    }
}

enum Feed {
    Manual {
        text: Arc<str>,
        started: Instant,
        timeout: Option<u8>,
    },
    Sidecar(Weak<()>),
}
struct Clock<'a> {
    identity: &'a Arc<()>,
    ms: u64,
    visible: bool,
}
impl<'a> Clock<'a> {
    fn from_decoder(d: &'a crate::video::Decoder, visible: bool) -> Option<Self> {
        let status = d.0.status();
        (!status.ended).then_some(Self {
            identity: &d.1,
            ms: status.position_ms,
            visible,
        })
    }
}
impl Feed {
    // None ends a session. An empty Display is an inter-cue gap.
    fn frame(
        &self,
        now: Instant,
        track: Option<&Track>,
        clock: Option<Clock<'_>>,
        delay: i32,
    ) -> Option<Display> {
        match self {
            Self::Manual {
                text,
                started,
                timeout,
            } => {
                let age = now.saturating_duration_since(*started).as_secs().min(255) as u8;
                if timeout.is_some_and(|t| age >= t) {
                    return None;
                }
                Some(Display {
                    text: Some(text.clone()),
                    age: if timeout.is_some() { age } else { 0 },
                })
            }
            Self::Sidecar(owner) => {
                let current = clock?;
                if !Arc::ptr_eq(&owner.upgrade()?, current.identity) {
                    return None;
                }
                let track = track?;
                Some(Display {
                    text: if current.visible {
                        track.at(current.ms, delay)
                    } else {
                        None
                    },
                    age: 0,
                })
            }
        }
    }
}
pub(crate) struct Panel {
    speech: speech::Console,
    draft: Field,
    _updates: Subscription,
    hold: bool,
    feed: Option<Feed>,
    display: Display,
    track: Option<Track>,
    selected: usize,
    delay: i32,
    picking: bool,
    serial: u64,
    note: String,
}
impl Panel {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let draft = field("", "Type a caption for review", 2, w, cx);
        let events = cx.subscribe(&draft, |d, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                d.invalidate_caption_lookup();
                if d.page == "Captions" {
                    cx.notify();
                }
            }
        });
        Self {
            speech: speech::Console::default(),
            draft,
            _updates: events,
            hold: false,
            feed: None,
            display: Display::default(),
            track: None,
            selected: 0,
            delay: 0,
            picking: false,
            serial: 0,
            note: String::new(),
        }
    }
    pub(crate) fn stop(&mut self) {
        self.stop_speech(true);
        self.feed = None;
    }
    fn timed(&self) -> bool {
        matches!(self.feed, Some(Feed::Sidecar(_)))
    }
}
impl Desk {
    pub(crate) fn tick_captions(&mut self, cx: &mut App) -> bool {
        let changed = self.tick_speech();
        let panel = &mut self.captions;
        if (self.locked || self.page != "Captions") && panel.picking {
            panel.serial = panel.serial.wrapping_add(1);
            panel.picking = false;
        }
        if let Some(decoder) = &self.decoder {
            decoder.0.caption_clock(panel.timed());
        }
        if panel.feed.is_none() && panel.display.text.is_none() {
            return changed;
        }
        let was_timed = panel.timed();
        let clock = if was_timed {
            self.decoder
                .as_ref()
                .and_then(|d| Clock::from_decoder(d, !self.screen.hide_bg))
        } else {
            None
        };
        let next = panel
            .feed
            .as_ref()
            .and_then(|f| f.frame(Instant::now(), panel.track.as_ref(), clock, panel.delay));
        let ended = next.is_none() && panel.feed.is_some();
        if ended {
            panel.feed = None;
            if was_timed {
                panel.note =
                    "Video ended or changed. Start subtitles again for another video.".into();
            }
        }
        let next = next.unwrap_or_default();
        if panel.display == next {
            return changed || ended;
        }
        panel.display = next.clone();
        cx.set_global(next);
        true
    }
    fn caption_timeout(&self) -> u8 {
        self.screen
            .current
            .iter()
            .flat_map(|c| c.layers.iter())
            .filter_map(|l| match l.widget.as_deref() {
                Some(Widget::Captions(i)) => Some(i.seconds),
                _ => None,
            })
            .max()
            .unwrap_or(5)
    }
}
