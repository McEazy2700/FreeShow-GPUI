//! Local audio feedback and transport. Only session-reviewed playlists
//! can be started remotely. No song paths are included in responses.
use super::{Control, Desk, Playlist, playback::public_id};
use crate::api::Track;
use anyhow::{Context as _, Result, ensure};
use freeshow_media::Status;
use serde_json::{Value as V, json};
fn summary(id: &str, list: &Playlist) -> V {
    // The legacy map and mode may include arbitrary profile strings. Never
    // expose a path-shaped identifier or unrelated custom mode payload.
    let mode = if list.mode == "shuffle" {
        "shuffle"
    } else {
        "default"
    };
    json!({
        "id": public_id(id).then_some(id),
        "name": list.name.chars().take(128).collect::<String>(),
        "songCount": list.songs.len(),
        "mode": mode,
        "volume": list.volume,
        "loop": list.looping,
        "autoNext": list.auto_next,
        "crossfade": list.crossfade
    })
}
impl Desk {
    pub(crate) fn api_playlists(&self) -> V {
        let mut result = json!({});
        for (id, p) in self.audio.lists.iter().take(256) {
            if public_id(id) {
                result[id] = summary(id, p);
                result[id]["canStart"] = json!(self.api.playback.list_allowed(id, p));
            }
        }
        result
    }
    pub(crate) fn api_playlist(&self, id: Option<&str>) -> V {
        if id.is_some_and(|id| !public_id(id)) {
            return V::Null;
        }
        for (n, deck) in self.player.1.decks.iter().enumerate() {
            if let Some(d) = deck
                && id.is_none_or(|k| k == d.id)
            {
                let mut data = summary(&d.id, &d.list);
                data["index"] = json!(d.index());
                data["channelId"] = json!(if n == 0 { "deck_a" } else { "deck_b" });
                data["paused"] = json!(d.paused);
                data["muted"] = json!(d.muted);
                return data;
            }
        }
        id.and_then(|key| self.audio.lists.get(key).map(|list| summary(key, list)))
            .unwrap_or(V::Null)
    }
    pub(crate) fn api_audio_channel(&self, channel: Option<&str>) -> Result<Option<usize>> {
        match channel {
            Some("main") => Ok(None),
            Some("deck_a") => Ok(Some(0)),
            Some("deck_b") => Ok(Some(1)),
            None => Ok(if self.player.0.is_some() {
                None
            } else {
                self.player.1.decks.iter().position(Option::is_some)
            }),
            _ => anyhow::bail!("Unknown audio channel"),
        }
    }
    pub(crate) fn api_audio_status(&self, index: Option<usize>) -> Option<Status> {
        let Some(i) = index else {
            return self.player.0.as_ref().map(|p| p.status());
        };
        let d = self.player.1.decks.get(i)?.as_ref()?;
        let (position_ms, end) = d.position();
        Some(Status {
            paused: d.paused,
            muted: d.muted,
            repeat: d.list.looping,
            volume: d.volume(),
            position_ms,
            duration_ms: end.unwrap_or_default(),
            ended: false,
        })
    }
    pub(crate) fn api_deck(&mut self, n: Option<usize>, control: Track) -> Result<()> {
        ensure!(!self.locked && self.page != "Edit", "Output locked");
        let slots = &mut self.player.1.decks;
        let i = n
            .or_else(|| slots.iter().position(Option::is_some))
            .context("No playing playlist")?;
        let slot = slots.get_mut(i).context("Playlist unavailable")?;
        let deck = slot.as_mut().context("No playing playlist")?;
        match control {
            Track::Set(c) => deck.control(c)?,
            Track::Mute(v) => deck.control(Control::Mute(v.unwrap_or(!deck.muted)))?,
            Track::Next(back) => deck.step(back)?,
            Track::Stop => *slot = None,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Playlist, summary};
    #[test]
    fn summaries_exclude_song_paths_and_external_metadata() {
        let mut p = Playlist::default();
        p.insert("private/confidential.mp3".into());
        p.extra.insert("token".into(), serde_json::json!("private"));
        let info = summary("list", &p);
        assert_eq!(info["songCount"], 1);
        assert!(!info.to_string().contains("private"));
        assert!(!info.to_string().contains("confidential"));
        p.mode = "private/token".into();
        let info = summary("/private/list", &p);
        assert!(info["id"].is_null());
        assert_eq!(info["mode"], "default");
        assert!(!info.to_string().contains("private"));
    }
}
