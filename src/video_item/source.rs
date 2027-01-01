//! Parsing FreeShow item metadata never opens the source. Only an explicit
//! review in Player grants permission to inspect and play a particular file.
use crate::{Cue, V, filters::Plan, local_file, string, video};
use anyhow::{Context as _, Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub(super) const LIMIT: usize = 2;

#[derive(Debug, PartialEq)]
pub(crate) struct Source {
    pub(super) path: PathBuf,
    pub(super) repeat: bool,
    pub(super) clip: Option<super::trim::Clip>,
    pub(super) filter: Option<Arc<Plan>>,
    problem: Option<&'static str>,
}
impl Source {
    pub(crate) fn read(item: &V) -> Option<Arc<Self>> {
        let path = Path::new(item["src"].as_str()?);
        if item["type"] != "media"
            || !matches!(string(&item["mediaType"]), "" | "file" | "video")
            || !video::video(path)
            || !eligible(path)
        {
            return None;
        }
        let filter = Plan::media(item);
        let css = item["filters"]
            .as_str()
            .unwrap_or_else(|| string(&item["filter"]))
            .trim();
        let nondefault = |key: &str, default: f64| {
            let v = &item[key];
            !v.is_null() && v.as_f64().or_else(|| v.as_str()?.parse().ok()) != Some(default)
        };
        let clip = super::trim::Clip::read(item);
        let problem = if clip.is_err() {
            Some("Invalid video trim. Use seconds with an end after the start")
        } else if nondefault("speed", 1.) {
            Some("Variable-speed video requires a pre-edited file")
        } else if item["flipped"] == true
            || item["flippedY"] == true
            || !matches!(string(&item["blend"]), "normal" | "")
        {
            Some("Unsupported video flip or blend")
        } else if !matches!(css, "" | "none") && filter.is_none() {
            Some("Unsupported video filter")
        } else {
            None
        };
        Some(Arc::new(Self {
            path: path.to_owned(),
            repeat: item["loop"] != false,
            clip: clip.ok().flatten(),
            filter,
            problem,
        }))
    }
}

pub(crate) fn eligible(path: &Path) -> bool {
    let Some(s) = path.to_str() else { return false };
    if !local_file(path)
        || !path.is_absolute()
        || s.len() > 4096
        || s.contains("://")
        || s.chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return false;
    }
    path.components().all(|c| match c {
        Component::Normal(v) => !v.to_string_lossy().contains(':'),
        Component::RootDir => true,
        #[cfg(windows)]
        Component::Prefix(p) => matches!(p.kind(), std::path::Prefix::Disk(_)),
        _ => false,
    })
}

pub(super) fn sources(cue: &Cue) -> Result<Vec<Arc<Source>>> {
    let mut list = Vec::<Arc<Source>>::with_capacity(LIMIT);
    for l in cue.layers.iter() {
        let Some(source) = &l.video else { continue };
        if let Some(reason) = source.problem {
            anyhow::bail!(reason)
        }
        ensure!(
            l.crop.as_ref().is_none_or(|crop| crop.inner().is_some()),
            "Invalid video crop. Reset it in Edit"
        );
        if let Some(other) = list.iter().find(|v| v.path == source.path) {
            ensure!(
                source == other,
                "Use the same trim, loop and filter settings for copies of a video"
            );
            continue;
        }
        ensure!(
            list.len() < LIMIT,
            "Use at most two different videos on one slide"
        );
        list.push(source.clone());
    }
    Ok(list)
}

#[derive(PartialEq)]
pub(super) struct Stamp {
    length: u64,
    modified: SystemTime,
}
impl Stamp {
    pub fn inspect(path: &Path) -> Result<Self> {
        ensure!(eligible(path) && video::video(path), "Select a local video");
        #[cfg(windows)]
        {
            use std::path::Prefix;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetDriveTypeW(root: *const u16) -> u32;
            }
            let Some(Component::Prefix(prefix)) = path.components().next() else {
                anyhow::bail!("Select a local drive")
            };
            let Prefix::Disk(letter) = prefix.kind() else {
                anyhow::bail!("Select a local drive")
            };
            let root = [letter as u16, 58, 92, 0];
            // SAFETY: root holds a NUL-terminated UTF-16 drive root for
            // this synchronous call. Reject mapped network drives before
            // reading any metadata, including parent directory metadata.
            ensure!(
                matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6),
                "Select a local drive"
            );
        }
        // Walk outward from the root. Do not follow a link to a share or
        // device when checking a file that was reviewed on an earlier take.
        let mut here = PathBuf::new();
        for part in path.components() {
            here.push(part);
            if matches!(part, Component::Normal(_)) {
                let meta =
                    fs::symlink_metadata(&here).context("Cannot inspect approved video path")?;
                ensure!(
                    !meta.file_type().is_symlink(),
                    "Choose the video directly, without links"
                );
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "Choose the local video without reparse points"
                    );
                }
            }
        }
        let meta = fs::symlink_metadata(path)?;
        ensure!(meta.is_file(), "A regular local video file is required");
        // Refuse text playlists or redirects renamed to video extensions.
        let mut head = [0u8; 16];
        fs::File::open(path)?.read_exact(&mut head)?;
        ensure!(
            &head[4..8] == b"ftyp"
                || head.starts_with(&[0x1a, 0x45, 0xdf, 0xa3])
                || (&head[..4] == b"RIFF" && &head[8..12] == b"AVI ")
                || head
                    == [
                        0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa,
                        0x00, 0x62, 0xce, 0x6c
                    ],
            "Expected an MP4, MOV, WebM, MKV, AVI or WMV container"
        );
        Ok(Self {
            length: meta.len(),
            modified: meta.modified()?,
        })
    }
}
