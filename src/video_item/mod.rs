//! One native decoder per approved, distinct slide source. New frames are
//! separate from immutable cues and style caches. No playback in thumbnails.
mod source;
#[cfg(test)]
mod tests;
mod trim;
mod view;
pub(crate) use view::draw;

use crate::{Desk, Screen, video};
use anyhow::{Context as _, Result, ensure};
use freeshow_media::Control;
use gpui::{RenderImage, Window};
pub(crate) use source::Source;
pub(crate) use source::eligible;
use source::{Stamp, sources};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Review,
    Allow,
    Cancel,
    Pause(bool),
    Restart,
    Stop,
}

#[derive(Clone)]
struct Frame {
    source: Arc<Source>,
    picture: Arc<RenderImage>,
}
#[derive(Clone, Default)]
pub(crate) struct Frames(Option<Arc<Vec<Frame>>>);
impl Frames {
    pub(crate) fn get(&self, source: &Arc<Source>) -> Option<&Arc<RenderImage>> {
        self.0
            .as_ref()?
            .iter()
            .find(|f| Arc::ptr_eq(source, &f.source) || source == &f.source)
            .map(|f| &f.picture)
    }
    fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.0
            .iter()
            .flat_map(|frames| frames.iter().map(|f| &f.picture))
    }
}

// A frame can be both the frozen outgoing image and the current picture.
// Match by identity, never layer number: a transition or reordering of
// boxes must not remove a texture still used by another occurrence.
#[derive(Default)]
pub(crate) struct Tracker(Vec<(Arc<RenderImage>, video::Presented)>);
impl Tracker {
    pub(crate) fn update(&mut self, scene: &Screen, w: &Window) {
        let visible = || {
            scene
                .video_items
                .pictures()
                .chain(scene.old_video_items.pictures())
        };
        self.0.retain_mut(|(image, slot)| {
            if !scene.hide_bg && visible().any(|f| Arc::ptr_eq(image, f)) {
                return true;
            }
            slot.update(&None, w);
            false
        });
        if scene.hide_bg {
            return;
        }
        for f in visible() {
            if self.0.iter().any(|(image, _)| Arc::ptr_eq(image, f)) {
                continue;
            }
            let mut slot = video::Presented::default();
            slot.update(&Some(f.clone()), w);
            self.0.push((f.clone(), slot))
        }
    }
}

#[derive(PartialEq)]
struct Review {
    position: (String, usize),
    paths: Vec<Arc<Source>>,
}
impl Review {
    fn capture(scene: &Screen) -> Result<Self> {
        ensure!(
            !scene.hide_bg,
            "Restore media before reviewing slide videos"
        );
        let position = scene.position.clone().context("Take a slide first")?;
        let paths = sources(scene.current.as_ref().context("No live slide")?)?;
        ensure!(!paths.is_empty(), "No visible slide videos");
        Ok(Self { position, paths })
    }
}
struct Permit {
    source: Arc<Source>,
    stamp: Stamp,
}
struct Playing {
    source: Arc<Source>,
    decoder: video::Decoder,
    trim: Option<trim::Transport>,
    last: Option<Arc<RenderImage>>,
}
impl Playing {
    fn open(p: &Permit) -> Result<Self> {
        ensure!(
            Stamp::inspect(&p.source.path)? == p.stamp,
            "Video changed. Review again"
        );
        // The media service starts all video sources muted. Never route
        // audio, even when an imported item's metadata requests sound.
        let decoder = video::Decoder::start(&p.source.path, None)?;
        let trim = p.source.clip.map(trim::Transport::new);
        if let Some(clip) = p.source.clip {
            decoder.0.enable_frame_clock(clip.end);
        }
        decoder
            .0
            .control(Control::Repeat(trim.is_none() && p.source.repeat))?;
        Ok(Self {
            source: p.source.clone(),
            decoder,
            trim,
            last: None,
        })
    }
}

#[derive(Default)]
pub(crate) struct Deck {
    review: Option<Review>,
    permits: Vec<Permit>,
    playing: Vec<Playing>,
    paused: bool,
    held: bool,
    pub(crate) presented: Tracker,
}
impl Deck {
    pub(crate) fn running(&self) -> bool {
        !self.held
            && self.playing.iter().any(|p| {
                p.trim
                    .as_ref()
                    .map_or_else(|| !p.decoder.0.status().ended, |t| !t.done())
            })
    }
    fn publish(&self, s: &mut Screen) {
        s.video_items.0 = (!self.playing.is_empty()).then(|| {
            Arc::new(
                self.playing
                    .iter()
                    .filter_map(|p| {
                        Some(Frame {
                            source: p.source.clone(),
                            picture: p.last.clone()?,
                        })
                    })
                    .collect(),
            )
        });
    }
    fn pause(&mut self, held: bool) -> Result<()> {
        if self.held != held {
            for p in &mut self.playing {
                if let Some(t) = &mut p.trim {
                    if !held {
                        t.resume();
                    }
                    if t.controlled() {
                        continue;
                    }
                }
                p.decoder.0.control(Control::Pause(held))?;
            }
            self.held = held;
        }
        Ok(())
    }
    fn stop(&mut self, s: &mut Screen) {
        self.permits.clear();
        self.playing.clear();
        self.review = None;
        self.held = false;
        self.paused = false;
        s.video_items = Default::default();
        s.old_video_items = Default::default();
    }
    fn permit(&mut self, review: &Review) -> Result<()> {
        let additions = review
            .paths
            .iter()
            .map(|source| {
                Ok(Permit {
                    source: source.clone(),
                    stamp: Stamp::inspect(&source.path)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        self.permits.retain(|p| !review.paths.contains(&p.source));
        for entry in additions {
            if self.permits.len() == 16 {
                self.permits.remove(0);
            }
            self.permits.push(entry);
        }
        self.paused = false;
        Ok(())
    }

    fn reconcile(&mut self, s: &mut Screen, locked: bool, player: bool) -> Result<()> {
        if !player || locked || s.hide_bg {
            self.review = None;
        }
        if locked {
            return self.pause(true);
        }
        if self.permits.is_empty() && self.review.is_none() {
            return Ok(());
        }
        let target = s
            .current
            .as_ref()
            .filter(|_| !s.hide_bg)
            .and_then(|c| sources(c).ok())
            .unwrap_or_default();
        if self
            .review
            .as_ref()
            .is_some_and(|r| r.paths != target || Some(&r.position) != s.position.as_ref())
        {
            self.review = None;
        }
        // A cue containing a new, unapproved file stays dark as a unit.
        let all = target
            .iter()
            .all(|v| self.permits.iter().any(|p| p.source == *v));
        let mut changed = false;
        self.playing.retain(|p| {
            let keep = all && target.contains(&p.source);
            changed |= !keep;
            keep
        });
        if all {
            for source in &target {
                if !self.playing.iter().any(|p| p.source == *source) {
                    let p = self
                        .permits
                        .iter()
                        .find(|p| p.source == *source)
                        .context("Review required")?;
                    self.playing.push(Playing::open(p)?);
                    changed = true;
                }
            }
        }
        if changed {
            self.paused = false;
        }
        if changed || (s.video_items.0.is_none() && !self.playing.is_empty()) {
            self.publish(s);
        }
        self.pause(self.paused)
    }

    fn poll(&mut self, s: &mut Screen) -> Result<bool> {
        if self.held {
            return Ok(false);
        }
        let mut changed = false;
        for player in &mut self.playing {
            let ready = if let Some(trim) = &mut player.trim {
                trim.poll(&player.decoder, &player.source)?
            } else {
                player
                    .decoder
                    .program_frame(player.source.filter.as_ref())?
            };
            if let Some(frame) = ready {
                player.last = Some(frame);
                changed = true;
            }
        }
        if changed {
            self.publish(s)
        }
        Ok(changed)
    }
}
impl Desk {
    pub(crate) fn stop_slide_videos(&mut self) {
        self.slide_videos.stop(&mut self.screen)
    }
    pub(crate) fn guard_slide_videos(&mut self) {
        if let Err(e) =
            self.slide_videos
                .reconcile(&mut self.screen, self.locked, self.drawer == "Player")
        {
            self.stop_slide_videos();
            self.status = format!("Slide video • {e}");
        }
    }
    pub(crate) fn tick_slide_videos(&mut self) -> bool {
        match self.slide_videos.poll(&mut self.screen) {
            Ok(changed) => changed,
            Err(e) => {
                self.stop_slide_videos();
                self.status = format!("Slide video • {e}");
                true
            }
        }
    }
    pub(crate) fn video_item_action(&mut self, op: Action) -> Result<()> {
        use Action::*;
        ensure!(self.drawer == "Player", "Open Player for slide videos");
        if matches!(op, Stop) {
            self.stop_slide_videos();
            return Ok(());
        }
        ensure!(!self.locked, "Unlock output to play slide videos");
        let d = &mut self.slide_videos;
        match op {
            Review => d.review = Some(self::Review::capture(&self.screen)?),
            Allow => {
                let review = d.review.take().context("Review slide videos first")?;
                ensure!(
                    self::Review::capture(&self.screen)? == review,
                    "The live slide changed. Review again"
                );
                d.permit(&review)?;
            }
            Cancel => d.review = None,
            Pause(paused) => d.paused = paused,
            Restart => {
                for p in &mut d.playing {
                    if let Some(t) = &mut p.trim {
                        t.restart(&p.decoder)?;
                    } else {
                        p.decoder.0.control(Control::Seek(0))?;
                        p.decoder.0.control(Control::Pause(false))?;
                    }
                }
                d.paused = false;
            }
            Stop => unreachable!(),
        }
        Ok(())
    }
}
