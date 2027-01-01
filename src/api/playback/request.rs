//! Parse the transport vocabulary without touching a filesystem. A supplied
//! path is only an exact-match key for a session grant.
use anyhow::{Context, Result, ensure};
use serde_json::Value as V;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Audio,
    Video,
    Image,
}
impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
            Self::Image => "image",
        }
    }
    pub(super) fn infer(path: &Path) -> Result<Self> {
        Ok(match crate::show::ext(path).as_str() {
            "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg" => Self::Audio,
            "jpg" | "jpeg" | "webp" | "png" | "gif" => Self::Image,
            _ if crate::video::video(path) => Self::Video,
            _ => anyhow::bail!("Unsupported media type"),
        })
    }
}

#[derive(PartialEq)]
pub(super) enum Selector {
    Playlist {
        name: bool,
        key: String,
        deck: Option<usize>,
    },
    File {
        path: bool,
        key: String,
        audio: bool,
        kind: Option<Kind>,
        muted: bool,
        repeat: bool,
    },
}

#[derive(PartialEq)]
pub(crate) struct Start(pub(super) Selector);
impl std::fmt::Debug for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session playback request")
    }
}
fn fields(data: &V, allowed: &[&str]) -> Result<()> {
    let args = data.as_object().context("Expected playback options")?;
    ensure!(
        args.keys().all(|k| allowed.contains(&k.as_str())),
        "Unsupported playback option"
    );
    Ok(())
}
fn value(v: &V, limit: usize) -> Result<&str> {
    let s = v.as_str().context("Specify the playback target")?;
    ensure!(
        !s.is_empty() && s.len() <= limit && s.trim() == s && !s.chars().any(char::is_control),
        "Invalid playback target"
    );
    Ok(s)
}
fn flag(data: &V, key: &str) -> Result<bool> {
    data.get(key).map_or(Ok(true), |v| {
        v.as_bool().context("Expected a playback flag")
    })
}
pub(in crate::audio) fn public_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.trim() == id
        && !id.contains(['/', '\\', ':'])
        && !id.chars().any(char::is_control)
}
impl Start {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let action = value(&data["action"], 64)?;
        if matches!(action, "start_playlist" | "name_start_playlist") {
            let name = action == "name_start_playlist";
            let field = if name { "value" } else { "id" };
            fields(data, &["action", field, "channelId"])?;
            let key = value(&data[field], 512)?;
            ensure!(
                if name {
                    !key.contains(['{', '}'])
                } else {
                    public_id(key)
                },
                "Choose a local playlist"
            );
            let deck = match data.get("channelId") {
                None => None,
                Some(v) if v == "deck_a" => Some(0),
                Some(v) if v == "deck_b" => Some(1),
                _ => anyhow::bail!("Choose deck_a or deck_b"),
            };
            return Ok(Self(Selector::Playlist {
                name,
                key: key.into(),
                deck,
            }));
        }
        ensure!(
            matches!(action, "play_audio" | "start_audio_effect" | "play_media"),
            "Unknown playback request"
        );
        let audio = action != "play_media";
        let path = data.get("path").is_some();
        let field = if path { "path" } else { "id" };
        let key = value(&data[field], 4096)?;
        if path {
            super::super::interchange::local(Path::new(key))?;
        } else {
            ensure!(public_id(key), "Unknown playback ID");
        }
        if audio {
            fields(data, &["action", field, "channelId", "data"])?;
            ensure!(
                data.get("channelId").is_none_or(|v| v == "main"),
                "Individual audio uses main"
            );
        } else {
            fields(data, &["action", field, "data", "index"])?;
            ensure!(
                data.get("index").is_none_or(|v| v.as_u64() == Some(0)),
                "Page selection is unavailable"
            );
        }
        let options = &data["data"];
        if data.get("data").is_some() {
            fields(
                options,
                if audio {
                    &["type"]
                } else {
                    &["type", "loop", "muted"]
                },
            )?;
        }
        let kind = match options.get("type") {
            None => None,
            Some(v) if audio && v == "audio" => Some(Kind::Audio),
            Some(v) if !audio && v == "image" => Some(Kind::Image),
            Some(v) if !audio && v == "video" => Some(Kind::Video),
            _ => anyhow::bail!("Unsupported playback type"),
        };
        if path {
            let ext = Kind::infer(Path::new(key))?;
            ensure!(
                (ext == Kind::Audio) == audio && kind.is_none_or(|k| k == ext),
                "Playback type mismatch"
            );
        }
        Ok(Self(Selector::File {
            path,
            key: key.into(),
            audio,
            kind,
            muted: flag(options, "muted")?,
            repeat: flag(options, "loop")?,
        }))
    }
}
