//! Local-only playlist interchange. Parsing never opens an audio reference.
//! Inspect the actual audio only after the operator confirms the selection.
use super::model::{Cue, LIMIT, Playlist};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_PATH: usize = 4096;
pub(super) const REVIEWED: &str = "gpuiLocalPlaylist";
pub(super) struct Preview {
    pub lists: Vec<Playlist>,
    pub rejected: usize,
}

fn clean(value: &str) -> bool {
    !value.chars().any(|c| {
        c.is_control()
            || matches!(c,'\u{2028}'|'\u{2029}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    })
}

fn plain(part: &str) -> bool {
    let base = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !part.ends_with([' ', '.'])
        && !part.contains([':', '?', '*', '<', '>', '|', '"', '\\'])
        && !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            base.strip_prefix(p)
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
}

pub(super) fn local(path: &Path) -> Result<()> {
    let raw = path.to_str().context("Use UTF-8 paths")?;
    ensure!(
        raw.len() <= MAX_PATH
            && clean(raw)
            && path.is_absolute()
            && !raw.starts_with(['\\'])
            && !raw.starts_with("//"),
        "Use a local absolute path"
    );
    for c in path.components() {
        match c {
            Component::Normal(v) => {
                ensure!(plain(v.to_str().unwrap_or_default()), "Unsafe filename")
            }
            Component::RootDir => {}
            #[cfg(windows)]
            Component::Prefix(p) if matches!(p.kind(), std::path::Prefix::Disk(_)) => {}
            _ => anyhow::bail!("Unsupported path"),
        }
    }
    Ok(())
}

// Check from the root down to avoid following a link or Windows junction
// while inspecting descendants. Never probe the contents of a UNC path.
pub(super) fn inspect(path: &Path, directory: bool) -> Result<fs::Metadata> {
    local(path)?;
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        let Some(Component::Prefix(p)) = path.components().next() else {
            anyhow::bail!("Local drive required")
        };
        let std::path::Prefix::Disk(letter) = p.kind() else {
            anyhow::bail!("Local drive required")
        };
        let root = [letter as u16, 58, 92, 0];
        // SAFETY: NUL-terminated UTF-16 drive root lives through the call.
        ensure!(
            matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 5 | 6),
            "Network drives are unsupported"
        );
    }
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = fs::symlink_metadata(ancestor).context("Missing playlist or track")?;
        ensure!(!meta.is_symlink(), "Links are unsupported");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Reparse points are unsupported"
            );
        }
        if ancestor == path {
            ensure!(
                if directory {
                    meta.is_dir()
                } else {
                    meta.is_file()
                },
                "Unexpected file type"
            );
            return Ok(meta);
        }
        ensure!(meta.is_dir(), "Invalid parent directory");
    }
    anyhow::bail!("Missing path")
}

fn track(folder: &Path, raw: &str) -> Result<PathBuf> {
    ensure!(
        !raw.is_empty()
            && raw.len() <= MAX_PATH
            && clean(raw)
            && !raw.starts_with('\\')
            && !raw.starts_with("//")
            && !raw.starts_with("/\\")
            && raw.trim() == raw,
        "Expected a local audio filename"
    );
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    ensure!(
        path.is_absolute() || (!path.has_root() && !normalized.contains(':')),
        "URLs and drive-relative paths are unsupported"
    );
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        folder.join(path)
    };
    let mut result = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::ParentDir => ensure!(result.pop(), "Path crosses the drive root"),
            Component::CurDir => {}
            _ => result.push(part),
        }
    }
    local(&result)?;
    ensure!(
        matches!(
            crate::show::ext(&result).as_str(),
            "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "wma"
        ),
        "Unsupported audio extension"
    );
    Ok(result)
}

// Refuse text playlists and redirectors hidden behind media extensions.
// The platform player still validates the codec and file structure.
pub(super) fn check_track(path: &Path) -> Result<()> {
    inspect(path, false)?;
    let mut head = [0u8; 12];
    File::open(path)?.read_exact(&mut head)?;
    let valid = match crate::show::ext(path).as_str() {
        "mp3" | "aac" => head.starts_with(b"ID3") || head[0] == 0xff && head[1] & 0xe0 == 0xe0,
        "wav" => matches!(&head[..4], b"RIFF" | b"RF64" | b"RIFX") && &head[8..] == b"WAVE",
        "flac" => head.starts_with(b"fLaC") || head.starts_with(b"ID3"),
        "m4a" => &head[4..8] == b"ftyp",
        "ogg" => head.starts_with(b"OggS"),
        "wma" => head.starts_with(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]),
        _ => false,
    };
    ensure!(valid, "Expected a supported local audio file");
    Ok(())
}

pub(super) fn verify(list: &Playlist) -> Result<()> {
    for (i, path) in list.songs.iter().enumerate() {
        check_track(path).with_context(|| format!("Cannot use track {}", i + 1))?;
    }
    Ok(())
}

fn prepare(mut list: Playlist, folder: &Path) -> Result<Playlist> {
    ensure!(
        clean(&list.name) && matches!(list.mode.as_str(), "default" | "shuffle"),
        "Invalid playlist name or mode"
    );
    list.prepare()?;
    for (i, path) in list.songs.iter_mut().enumerate() {
        *path = track(folder, path.to_str().context("Use UTF-8 tracks")?)
            .with_context(|| format!("Invalid playlist entry {}", i + 1))?;
    }
    list.extra.insert(REVIEWED.into(), true.into());
    Ok(list)
}

fn m3u(text: &str, path: &Path) -> Result<Playlist> {
    let mut list = Playlist {
        name: path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported")
            .to_owned(),
        ..Default::default()
    };
    let mut title = None;
    for (index, line) in text.lines().enumerate() {
        ensure!(
            index < 32768 && line.len() <= MAX_PATH + 64 && clean(line),
            "Invalid or oversized playlist line"
        );
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        ensure!(
            !line.starts_with("#EXT-X-"),
            "HLS streaming playlists are unsupported"
        );
        if let Some(name) = line.strip_prefix("#PLAYLIST:") {
            list.name = name.trim().into();
        } else if let Some(info) = line.strip_prefix("#EXTINF:") {
            ensure!(title.is_none(), "Missing audio entry after EXTINF");
            let (_, name) = info.split_once(',').context("Malformed EXTINF")?;
            title = Some(name.trim().to_owned());
        } else if !line.starts_with('#') {
            ensure!(list.songs.len() < LIMIT, "Too many tracks");
            list.songs.push(line.into());
            list.gpui_cues.push(Cue {
                name: title.take().unwrap_or_default(),
                ..Default::default()
            });
        }
    }
    ensure!(
        title.is_none() && !list.songs.is_empty(),
        "Incomplete or empty playlist"
    );
    prepare(list, path.parent().context("Missing playlist folder")?)
}

// Decode only FreeShow's transport fields, skipping foreign fields without
// constructing arbitrary JSON trees. Bound both arrays during deserialization.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Upstream {
    name: String,
    #[serde(deserialize_with = "read_tracks")]
    songs: Vec<PathBuf>,
    mode: Option<String>,
    #[serde(rename = "loop")]
    looping: Option<bool>,
    auto_next: Option<bool>,
    crossfade: Option<f64>,
    volume: Option<f64>,
}

fn read_tracks<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> std::result::Result<Vec<PathBuf>, D::Error> {
    struct Tracks;
    impl<'de> serde::de::Visitor<'de> for Tracks {
        type Value = Vec<PathBuf>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an array of local audio paths")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut paths = Vec::new();
            while let Some(path) = seq.next_element::<PathBuf>()? {
                if paths.len() >= LIMIT {
                    return Err(serde::de::Error::custom("Too many tracks"));
                }
                paths.push(path);
            }
            Ok(paths)
        }
    }
    de.deserialize_seq(Tracks)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Synced {
    #[serde(deserialize_with = "read_lists")]
    audio_playlists: Vec<Playlist>,
}

fn read_lists<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> std::result::Result<Vec<Playlist>, D::Error> {
    struct Playlists;
    impl<'de> serde::de::Visitor<'de> for Playlists {
        type Value = Vec<Playlist>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of FreeShow playlists")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut lists = Vec::new();
            let mut total = 0;
            while let Some((_, item)) = map.next_entry::<serde::de::IgnoredAny, Upstream>()? {
                total += item.songs.len();
                if lists.len() >= 256 || total > LIMIT {
                    return Err(serde::de::Error::custom("Playlist limit exceeded"));
                }
                lists.push(Playlist {
                    name: item.name,
                    songs: item.songs,
                    mode: item.mode.unwrap_or_else(|| "default".into()),
                    looping: item.looping.unwrap_or(true),
                    auto_next: item.auto_next.unwrap_or(true),
                    crossfade: item.crossfade.unwrap_or_default(),
                    volume: item.volume.unwrap_or(1.),
                    ..Default::default()
                });
            }
            Ok(lists)
        }
    }
    de.deserialize_map(Playlists)
}

pub(super) fn load(path: &Path) -> Result<Preview> {
    let ext = crate::show::ext(path);
    ensure!(
        matches!(ext.as_str(), "m3u" | "m3u8" | "json"),
        "Choose a UTF-8 M3U, M3U8 or FreeShow settings JSON file"
    );
    ensure!(
        inspect(path, false)?.len() <= MAX_BYTES as u64,
        "Playlist exceeds 8 MiB"
    );
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("Save this playlist as UTF-8")?;
    ensure!(text.len() <= MAX_BYTES, "Playlist exceeds 8 MiB");
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if ext != "json" {
        return Ok(Preview {
            lists: vec![m3u(text, path)?],
            rejected: 0,
        });
    }
    // The typed envelope skips other synced settings (including credentials).
    let data: Synced = serde_json::from_str(text)
        .map_err(|_| anyhow::anyhow!("Choose FreeShow settings_synced.json with audioPlaylists"))?;
    let folder = path.parent().context("Missing playlist folder")?;
    let mut lists = Vec::new();
    let mut rejected = 0;
    for list in data.audio_playlists {
        if let Ok(list) = prepare(list, folder) {
            lists.push(list);
        } else {
            rejected += 1;
        }
    }
    ensure!(!lists.is_empty(), "No usable local FreeShow playlists");
    lists.sort_by_cached_key(|p| p.name.to_lowercase());
    Ok(Preview { lists, rejected })
}

pub(super) fn export(mut path: PathBuf, list: &Playlist) -> Result<()> {
    if path.extension().is_none() {
        path.set_extension("m3u8");
    }
    ensure!(
        matches!(crate::show::ext(&path).as_str(), "m3u" | "m3u8"),
        "Use a new .m3u or .m3u8 filename"
    );
    local(&path)?;
    let folder = path.parent().context("Missing destination folder")?;
    inspect(folder, true)?;
    ensure!(
        clean(&list.name) && !list.songs.is_empty(),
        "Choose a nonempty playlist with a single-line name"
    );
    let mut data = format!("#EXTM3U\n#PLAYLIST:{}\n", list.name);
    for (i, file) in list.songs.iter().enumerate() {
        local(file)?;
        let full = file.to_str().context("Use UTF-8 paths")?;
        ensure!(track(folder, full)? == *file, "Unsupported audio path");
        check_track(file)?;
        let entry = if let Ok(relative) = file.strip_prefix(folder) {
            format!("./{}", relative.display())
        } else {
            full.to_owned()
        };
        let label = &list.gpui_cues.get(i).context("Missing cue")?.name;
        ensure!(clean(label), "Use single-line cue names");
        data.push_str(&format!("#EXTINF:-1,{label}\n{entry}\n"));
        ensure!(data.len() <= MAX_BYTES, "Export exceeds 8 MiB");
    }
    let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(&path)
        .context("Choose a new playlist filename")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample(folder: &Path, name: &str) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, b"RIFF\x04\0\0\0WAVE").unwrap();
        path
    }

    #[test]
    fn utf8_m3u_and_m3u8_preserve_duplicates_labels_and_never_overwrite() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("audio")).unwrap();
        let song = sample(&root.join("audio"), "#夜.wav");
        let src = root.join("list.M3U");
        fs::write(&src,"\u{feff}#EXTM3U\r\n#PLAYLIST:Réunion\r\n#EXTINF:123,Opening, one\r\naudio\\#夜.wav\r\n# A comment\n#EXTINF:-1,Exit\n./audio/#夜.wav").unwrap();
        let list = load(&src).unwrap().lists.remove(0);
        assert_eq!(list.name, "Réunion");
        assert_eq!(list.songs, [song.clone(), song.clone()]);
        assert_eq!(list.title(0), "Opening, one");
        assert_eq!(list.title(1), "Exit");
        let out = root.join("copy.m3u8");
        export(root.join("copy"), &list).unwrap();
        let original = fs::read_to_string(&out).unwrap();
        assert!(!original.contains(root.to_str().unwrap()));
        let copy = load(&out).unwrap().lists.remove(0);
        assert_eq!(list.songs, copy.songs);
        assert_eq!(list.gpui_cues, copy.gpui_cues);
        assert!(export(out.clone(), &list).is_err());
        assert_eq!(fs::read_to_string(&out).unwrap(), original);
    }

    #[test]
    fn synced_settings_only_restore_local_playlist_transport_fields() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        sample(root, "local.wav");
        let src = root.join("settings_synced.json");
        fs::write(&src,json!({"obs":{"password":"sensitive"},"audioPlaylists":{
            "ignored":{"name":"Live","songs":["http://host/file.wav"]},
            "b":{"name":"Zulu","songs":["local.wav"],"volume":0.8,"crossfade":5,"loop":false,"autoNext":false,"mode":"shuffle","cloudToken":"sensitive","gpuiCues":[{"name":"sensitive"}]},
            "a":{"name":"Alpha","songs":[]}
        }}).to_string()).unwrap();
        let p = load(&src).unwrap();
        assert_eq!((p.lists.len(), p.rejected), (2, 1));
        let list = &p.lists[1];
        verify(list).unwrap();
        assert_eq!(list.name, "Zulu");
        assert!(!list.looping && !list.auto_next);
        assert_eq!((list.level(), list.cross_ms()), (80, 5000));
        assert_eq!(list.mode, "shuffle");
        assert!(!serde_json::to_string(list).unwrap().contains("sensitive"));
    }

    #[test]
    fn local_only_paths_and_bounded_utf8_playlist() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("a.m3u8");
        for entry in [
            r"\\server\file.wav",
            "//server/file.wav",
            r"\\?\C:\secret.wav",
            "file:///tmp/t.wav",
            "rtsp://host/a.wav",
            "C:device.mp3",
            "CON.wav",
            "lpt1.wav",
            "remote.wav:bad.wav",
            "bad\0.wav",
            "a.m3u8",
            "bad\rb.wav",
            "../sub/https://evil/track.mp3",
            "#EXT-X-TARGETDURATION:9\na.wav",
            "#EXTINF:1,Incomplete",
            "a.wav\nhttps://host/file.mp3",
        ] {
            fs::write(&path, entry).unwrap();
            assert!(load(&path).is_err(), "accepted {entry}");
        }
        fs::write(&path, "a.wav\n".repeat(LIMIT + 1)).unwrap();
        assert!(load(&path).is_err());
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn preview_defers_file_checks_until_operator_review() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        let src = folder.join("list.m3u");
        fs::write(&src, "entry.wav").unwrap();
        let list = load(&src).unwrap().lists.remove(0);
        assert!(verify(&list).is_err());
        fs::write(folder.join("entry.wav"), b"#EXTM3U\nhttp://host/private").unwrap();
        assert!(verify(&list).is_err());
        assert!(export(folder.join("copy.m3u"), &list).is_err());
        assert!(!folder.join("copy.m3u").exists());
        sample(folder, "entry.wav");
        verify(&list).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn links_are_rejected_before_following_parent_or_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let track = sample(root, "track.wav");
        std::os::unix::fs::symlink(root, root.join("mirror")).unwrap();
        std::os::unix::fs::symlink(track, root.join("alias.wav")).unwrap();
        assert!(check_track(&root.join("mirror/track.wav")).is_err());
        assert!(check_track(&root.join("alias.wav")).is_err());
    }
}
