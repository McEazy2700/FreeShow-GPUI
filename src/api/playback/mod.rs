//! Session-scoped, operator-approved local playback. This adapter lives
//! under audio so the API sees neither file paths nor private deck state.
mod files;
mod panel;
mod request;
#[cfg(test)]
mod tests;
use super::{Deck, Playlist, model::Lists};
use crate::{Desk, Project, video};
use anyhow::{Context as _, Result, ensure};
use freeshow_media::Control;
use gpui::{Context, RenderImage};
use serde_json::{Value as V, json};
use std::{path::PathBuf, sync::Arc};

pub(crate) use files::Stamp;
pub(crate) use request::Start;
use request::{Kind, Selector, public_id};

const MAX_GRANTS: usize = 24;
const MAX_IMAGES: usize = 6;
const MAX_TRACKS: usize = 256;

#[derive(Clone, PartialEq)]
enum Source {
    File { path: PathBuf, kind: Kind },
    List { id: String, saved: Arc<Playlist> },
}
impl Source {
    fn file(path: PathBuf, audio: bool) -> Result<Self> {
        super::interchange::local(&path)?;
        let kind = Kind::infer(&path)?;
        ensure!((kind == Kind::Audio) == audio, "Check the file type");
        Ok(Self::File { path, kind })
    }
    fn playlist(id: &str, list: &Playlist) -> Result<Self> {
        ensure!(
            public_id(id) && !list.songs.is_empty() && list.songs.len() <= MAX_TRACKS,
            "Choose a playlist with 1–256 tracks"
        );
        ensure!(
            list.name.len() <= 512 && !list.name.chars().any(char::is_control),
            "Invalid playlist name"
        );
        for i in 0..list.songs.len() {
            super::interchange::local(&list.songs[i])?;
            super::interchange::local(&files::reviewed_track(list, i)?)?;
        }
        Ok(Self::List {
            id: id.to_owned(),
            saved: Arc::new(list.clone()),
        })
    }
    fn current(&self, p: &Project, lists: &Lists) -> bool {
        match self {
            Self::File { path, kind } => {
                let entries = if *kind == Kind::Audio {
                    &p.audio
                } else {
                    &p.media
                };
                entries.iter().any(|v| v.as_os_str() == path.as_os_str())
            }
            Self::List { id, saved } => lists.get(id) == Some(saved.as_ref()),
        }
    }
    fn validate(self) -> Result<Grant> {
        let (key, verified) = match &self {
            Self::File { path, kind } => {
                let (stamp, image) = files::review(path, *kind)?;
                (crate::id(), Verified::File { stamp, image })
            }
            Self::List { id, saved } => (id.clone(), Verified::List(files::tracks(saved)?)),
        };
        Ok(Grant {
            key,
            source: self,
            verified,
        })
    }
}

enum Verified {
    File {
        stamp: Stamp,
        image: Option<Arc<RenderImage>>,
    },
    List(Arc<[Stamp]>),
}
struct Grant {
    key: String,
    source: Source,
    verified: Verified,
}
impl Grant {
    fn summary(&self) -> V {
        match &self.source {
            Source::File { path, kind } => {
                json!({"id":self.key,"type":kind.name(),"name":super::model::filename(path)})
            }
            Source::List { saved, .. } => {
                json!({"id":self.key,"type":"playlist","name":saved.name,"songCount":saved.songs.len()})
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Access {
    grants: Vec<Arc<Grant>>,
    category: Option<panel::Category>,
    page: usize,
    review: Option<Source>,
    pending: Option<String>,
    notice: String,
}
impl Access {
    fn can_add(&self, source: &Source) -> Result<()> {
        ensure!(
            self.grants.len() < MAX_GRANTS,
            "Revoke a permission before adding another"
        );
        ensure!(
            !self.grants.iter().any(|grant| &grant.source == source),
            "Already allowed"
        );
        if matches!(
            source,
            Source::File {
                kind: Kind::Image,
                ..
            }
        ) {
            ensure!(
                self.grants
                    .iter()
                    .filter(|grant| matches!(
                        &grant.source,
                        Source::File {
                            kind: Kind::Image,
                            ..
                        }
                    ))
                    .count()
                    < MAX_IMAGES,
                "Revoke another image first"
            );
        }
        Ok(())
    }
    fn add(&mut self, grant: Grant, p: &Project, lists: &Lists) -> Result<()> {
        ensure!(
            grant.source.current(p, lists),
            "Library changed during review"
        );
        self.grants.retain(|g| g.source.current(p, lists));
        self.can_add(&grant.source)?;
        ensure!(
            self.grants.iter().all(|g| g.key != grant.key),
            "Playback ID collision"
        );
        self.grants.push(Arc::new(grant));
        Ok(())
    }
    fn select(&self, req: &Start, p: &Project, lists: &Lists) -> Result<Arc<Grant>> {
        let permitted = match &req.0 {
            Selector::Playlist { name, key, .. } => {
                let id = if *name {
                    let name = key.to_lowercase();
                    let mut matches = lists
                        .iter()
                        .filter(|(_, list)| list.name.to_lowercase() == name);
                    let (id, _) = matches.next().context("Playlist unavailable")?;
                    ensure!(matches.next().is_none(), "Ambiguous playlist name");
                    id
                } else {
                    key
                };
                self.grants
                    .iter()
                    .find(|g| matches!(&g.source,Source::List{id:allowed,..} if allowed==id))
            }
            Selector::File {
                path,
                key,
                audio,
                kind,
                ..
            } => self.grants.iter().find(|g| {
                let Source::File {
                    path: stored,
                    kind: actual,
                } = &g.source
                else {
                    return false;
                };
                let exact = if *path {
                    stored.to_str() == Some(key.as_str())
                } else {
                    &g.key == key
                };
                exact && *audio == (*actual == Kind::Audio) && kind.is_none_or(|k| k == *actual)
            }),
        };
        permitted
            .filter(|g| g.source.current(p, lists))
            .cloned()
            .context("Review this item in the API panel")
    }
    pub(in crate::audio) fn list_allowed(&self, id: &str, list: &Playlist) -> bool {
        self.grants.iter().any(
            |g| matches!(&g.source,Source::List{id:key,saved} if key==id && saved.as_ref()==list),
        )
    }
}

impl Desk {
    pub(crate) fn api_playback_items(&self) -> V {
        V::Array(
            self.api
                .playback
                .grants
                .iter()
                .filter(|g| g.source.current(self.project(), &self.audio.lists))
                .map(|g| g.summary())
                .collect(),
        )
    }
    pub(crate) fn api_start_playback(&mut self, req: Start, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.api_running() && !self.locked && self.page != "Edit",
            "Playback unavailable"
        );
        ensure!(
            self.timeline.project_api_idle(),
            "Stop the timeline before remote playback"
        );
        let allowed = self
            .api
            .playback
            .select(&req, self.project(), &self.audio.lists)?;
        match (&allowed.source, &allowed.verified, req.0) {
            (
                Source::List { id, saved },
                Verified::List(stamps),
                Selector::Playlist { deck, .. },
            ) => {
                let mut list = (**saved).clone();
                list.reviewed = Some(stamps.clone());
                let target = deck.unwrap_or(self.audio.target);
                let seed = uuid::Uuid::new_v4().as_u128() as u64;
                let first = if list.mode == "shuffle" {
                    seed as usize % list.songs.len()
                } else {
                    0
                };
                let slot = self
                    .player
                    .1
                    .decks
                    .get_mut(target)
                    .context("Invalid playlist deck")?;
                let deck = Deck::play(
                    id.clone(),
                    list,
                    first,
                    self.audio.now(),
                    seed,
                    self.routing.deck(target)?,
                    slot.as_mut(),
                )?;
                *slot = Some(deck);
            }
            (
                Source::File { path, kind },
                Verified::File { stamp, image },
                Selector::File { muted, repeat, .. },
            ) => {
                stamp.verify(path, *kind)?;
                if *kind == Kind::Audio {
                    ensure!(
                        !self.advance_on_end || self.wait_for_video,
                        "Stop automatic audio advance first"
                    );
                    self.player.play(path, self.routing.audio()?)?;
                } else {
                    ensure!(
                        !self.advance_on_end || !self.wait_for_video,
                        "Stop automatic video advance first"
                    );
                    ensure!(
                        !self.live.running(),
                        "Stop live capture before replacing media"
                    );
                    let decoder = if *kind == Kind::Video {
                        let d = video::Decoder::start(path, self.routing.video()?)?;
                        d.0.control(Control::Mute(muted))?;
                        d.0.control(Control::Repeat(repeat))?;
                        Some(d)
                    } else {
                        ensure!(image.is_some(), "Missing reviewed image");
                        None
                    };
                    self.stop_motion(cx);
                    self.decoder = decoder;
                    self.screen.motion = image.clone();
                    self.screen.hide_bg = false;
                }
            }
            _ => anyhow::bail!("Playback mismatch"),
        }
        Ok(())
    }
}
