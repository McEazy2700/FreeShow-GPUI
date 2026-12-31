//! Interchange with FreeShow .project files. A project reference and the show
//! it points to have distinct metadata. Keep both when opening a service.
use crate::{Arc, PathBuf, Project, Result, Show, V, ensure, ext, home, id, json, string};
use anyhow::Context as _;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek},
    path::Path,
};
pub(crate) mod archive;
const MAX_JSON: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 20000;

pub(crate) fn media_show(entry: &V) -> Result<Show> {
    let path = Path::new(string(&entry["id"]));
    let label = entry["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.file_stem().and_then(|s| s.to_str()).unwrap_or("Media"));
    let kind = string(&entry["type"]);
    let mut s = Show::new(label, &[(kind, "")]);
    let key = id();
    let mut asset = json!({"name":label,"path":path,"type":kind,"videoType":"foreground"});
    for field in ["muted", "loop", "filter"] {
        if let Some(value) = entry.get(field) {
            asset[field] = value.clone();
        }
    }
    if kind == "video" {
        if asset["loop"].is_null() {
            asset["loop"] = json!(false);
        }
        if asset["muted"].is_null() {
            asset["muted"] = json!(false);
        }
    }
    s.data["media"][&key] = asset;
    if kind == "audio" {
        s.order()[0]["audio"] = json!([key]);
    } else {
        s.order()[0]["background"] = json!(key);
    }
    if let Some(notes) = entry["notes"].as_str() {
        s.data["slides"][&s.cues[0].id]["notes"] = json!(notes);
    }
    s.compile()?;
    Ok(s)
}

fn overlay_show(entry: &V, overlay: &V) -> Result<Show> {
    let name = entry["name"]
        .as_str()
        .or(overlay["name"].as_str())
        .unwrap_or("Overlay");
    let mut s = Show::new(name, &[("Overlay", "")]);
    s.data["slides"][&s.cues[0].id]["items"] = overlay["items"].clone();
    s.compile()?;
    Ok(s)
}
fn supported(entry: &V) -> bool {
    let path = Path::new(string(&entry["id"]));
    if !crate::show::local_file(path) {
        return false;
    }
    match string(&entry["type"]) {
        "image" => matches!(ext(path).as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif"),
        "video" => crate::video::video(path),
        "audio" => matches!(
            ext(path).as_str(),
            "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
        ),
        _ => false,
    }
}

impl Project {
    pub fn from_export(path: &Path) -> Result<Self> {
        Self::read_export(path, &home().join("imports"))
    }
    fn read_export(path: &Path, imports: &Path) -> Result<Self> {
        let mut f = File::open(path)?;
        let mut magic = [0; 2];
        f.read_exact(&mut magic)?;
        f.rewind()?;
        if magic == *b"PK" {
            std::fs::create_dir_all(imports)?;
            // Failed CRC checks and invalid shows leave no extracted files.
            let stage = tempfile::Builder::new()
                .prefix("project-")
                .tempdir_in(imports)?;
            let data = futures::executor::block_on(archive::unpack(f, stage.path()))?;
            let project = Self::from_data(data)?;
            let _ = stage.keep();
            Ok(project)
        } else {
            let mut bytes = vec![];
            f.take(MAX_JSON + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= MAX_JSON, "Project exceeds 64 MiB");
            Self::from_data(serde_json::from_slice(
                bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
            )?)
        }
    }
    pub(crate) fn from_data(mut data: V) -> Result<Self> {
        let info = &data["project"];
        let refs = info["shows"]
            .as_array()
            .context("No show order in project")?;
        ensure!(refs.len() <= MAX_ENTRIES, "Too many items in this service");
        ensure!(
            data["shows"].is_object() || data["shows"].is_null(),
            "Invalid shows table"
        );
        let mut p = Project {
            name: string(&info["name"]).into(),
            agenda: string(&info["notes"]).into(),
            shows: vec![],
            ..Project::empty()
        };
        let mut seen = HashSet::new();
        let mut imported = HashSet::new();
        let mut entries = serde_json::Map::new();
        let mut pending = vec![];
        let mut hidden = 0;
        let mut reference_budget = 250_000usize;
        let mut repeat_budget = 64 * 1024 * 1024usize;
        let mut repeat_sizes = HashMap::new();
        let mut overlay_sizes = HashMap::new();
        for entry in refs {
            let key = string(&entry["id"]);
            let kind = string(&entry["type"]);
            let mut original_layout = V::Null;
            let mut show = match kind {
                "show" | "" => {
                    ensure!(!key.is_empty(), "Missing show ID");
                    let source = &data["shows"][key];
                    ensure!(source["settings"].is_object(), "Show {key} is missing");
                    // Guard against a tiny list of repeat references expanding a
                    // very large show into unbounded numbers of editable copies.
                    let count = source["slides"]
                        .as_object()
                        .map_or(0, |slides| slides.len());
                    reference_budget = reference_budget
                        .checked_sub(count.max(1))
                        .context("Too many slides across project entries")?;
                    if !imported.insert(key.to_string()) {
                        // Account for large embedded assets and metadata, even
                        // when this show contains just one slide.
                        let size = match repeat_sizes.entry(key) {
                            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                *e.insert(serde_json::to_vec(source)?.len())
                            }
                        };
                        repeat_budget = repeat_budget
                            .checked_sub(size)
                            .context("Repeated show data exceeds 64 MiB")?;
                    }
                    let mut doc = source.clone();
                    original_layout = doc["settings"]["activeLayout"].clone();
                    if let Some(layout) = entry["layout"].as_str().filter(|l| !l.is_empty()) {
                        ensure!(
                            doc["layouts"][layout].is_object(),
                            "Missing arrangement {layout} in show {key}"
                        );
                        doc["settings"]["activeLayout"] = json!(layout);
                    }
                    let mut s = Show {
                        key: key.into(),
                        data: doc,
                        cues: vec![],
                        groups: vec![],
                    };
                    s.compile()
                        .with_context(|| format!("Cannot load {}", s.name()))?;
                    s
                }
                "image" | "video" | "audio" if supported(entry) => {
                    let drawer = if kind == "audio" {
                        &mut p.audio
                    } else {
                        &mut p.media
                    };
                    let path = PathBuf::from(key);
                    if !drawer.contains(&path) {
                        drawer.push(path);
                    }
                    media_show(entry)?
                }
                "overlay" if data["overlays"][key]["items"].is_array() => {
                    let size = match overlay_sizes.entry(key) {
                        std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            *e.insert(serde_json::to_vec(&data["overlays"][key])?.len())
                        }
                    };
                    repeat_budget = repeat_budget
                        .checked_sub(size)
                        .context("Repeated overlay data exceeds 64 MiB")?;
                    overlay_show(entry, &data["overlays"][key])?
                }
                _ => {
                    if !matches!(kind, "section" | "DIVIDER") {
                        hidden += 1;
                    }
                    pending.push(entry.clone());
                    continue;
                }
            };
            if !seen.insert(show.key.clone()) {
                show.key = id();
                seen.insert(show.key.clone());
            }
            entries.insert(
                show.key.clone(),
                json!({"entry":entry,"layout":original_layout,"selected":show.layout(),"name":show.name(),"before":pending}),
            );
            pending.clear();
            p.shows.push(Arc::new(show));
        }
        ensure!(
            !p.shows.is_empty(),
            "No supported shows or media in this project"
        );
        data["project"]
            .as_object_mut()
            .unwrap()
            .remove("sourcePath");
        data["project"].as_object_mut().unwrap().remove("shows");
        if let Some(shows) = data["shows"].as_object_mut() {
            shows.retain(|id, _| !imported.contains(id));
        }
        // Only save metadata here. The editable show documents already live in p.shows.
        p.read_overlays(&mut data)?;
        p.interchange_data = Some(Arc::new(
            json!({"manifest":data,"entries":entries,"after":pending,"hidden":hidden}),
        ));
        Ok(p)
    }
    pub fn hidden_project_entries(&self) -> u64 {
        self.interchange_data
            .as_ref()
            .and_then(|s| s["hidden"].as_u64())
            .unwrap_or_default()
    }
    fn manifest(&self) -> Result<V> {
        let prior = self.interchange_data.as_deref().unwrap_or(&V::Null);
        let mut data = prior["manifest"].clone();
        if data.is_null() {
            data = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""});
        }
        ensure!(data["project"].is_object(), "Invalid project metadata");
        let mut shows = data["shows"].as_object().cloned().unwrap_or_default();
        let mut refs = vec![];
        let mut seen = HashSet::new();
        for s in &self.shows {
            ensure!(seen.insert(&s.key), "Duplicate show instance ID");
            let slot = &prior["entries"][&s.key];
            if let Some(prefix) = slot["before"].as_array() {
                refs.extend(prefix.iter().cloned());
            }
            let mut entry = slot["entry"].clone();
            if !entry.is_object() {
                entry = json!({"id":s.key,"name":s.name(),"type":"show","layout":s.layout()});
            }
            if !matches!(string(&entry["type"]), "show" | "") {
                if s.data["timestamps"]["modified"].is_null() {
                    refs.push(entry);
                    continue;
                }
                // A user who edited a standalone media item now has a real
                // show, with the original media plus any text and slide edits.
                entry["type"] = json!("show");
                entry["id"] = json!(s.key);
            }
            let mut doc = s.data.clone();
            if let Some(layout) = slot["layout"].as_str()
                && doc["layouts"][layout].is_object()
            {
                doc["settings"]["activeLayout"] = json!(layout);
            }
            let mut key = entry["id"].as_str().unwrap_or(&s.key).to_owned();
            // Repeated references can select different arrangements of one
            // document. Split the source only if their edits actually diverge.
            if shows.get(&key).is_some_and(|old| *old != doc) {
                key = s.key.clone();
                if shows.contains_key(&key) {
                    key = id();
                }
            }
            entry["id"] = json!(key);
            if slot["name"].as_str() != Some(s.name()) {
                entry["name"] = json!(s.name());
            }
            if slot["selected"].as_str() != Some(s.layout()) || slot["layout"].is_null() {
                entry["layout"] = json!(s.layout());
            }
            shows.insert(key, doc);
            refs.push(entry);
        }
        if let Some(old) = prior["entries"].as_object() {
            for (key, entry) in old {
                if !seen.contains(key)
                    && let Some(prefix) = entry["before"].as_array()
                {
                    refs.extend(prefix.iter().cloned());
                }
            }
        }
        if let Some(after) = prior["after"].as_array() {
            refs.extend(after.iter().cloned());
        }
        // Played is local to this service run in FreeShow. Keep it in the
        // native autosave and leave it out of shared .project exports.
        for entry in &mut refs {
            if entry["played"].is_boolean()
                && let Some(fields) = entry.as_object_mut()
            {
                fields.remove("played");
            }
        }
        data["project"]["shows"] = V::Array(refs);
        data["project"]["name"] = json!(self.name);
        if !self.agenda.is_empty() || data["project"].get("notes").is_some() {
            data["project"]["notes"] = json!(self.agenda);
        }
        data["shows"] = V::Object(shows);
        self.write_overlays(&mut data)?;
        Ok(data)
    }
    pub fn interchange(&self) -> Result<Vec<u8>> {
        let mut doc = self.manifest()?;
        doc.as_object_mut().unwrap().remove("files");
        Ok(serde_json::to_vec(&doc)?)
    }
    pub fn write_packed(&self, path: &Path) -> Result<usize> {
        futures::executor::block_on(archive::pack(self.manifest()?, path))
    }
}
#[cfg(test)]
mod tests {
    use super::archive::{asset_name, unpack};
    use super::*;
    #[test]
    fn project_preserves_order_and_links() {
        let p = Project::example();
        let doc = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
        let imported = Project::from_data(doc).unwrap();
        assert_eq!(p.shows.len(), imported.shows.len());
        assert_eq!(p.shows[1].key, imported.shows[1].key);
        assert!(Arc::ptr_eq(
            &imported.shows[1].cues[3].layers,
            &imported.shows[1].cues[5].layers
        ));
    }
    #[test]
    fn reads_packed_project() {
        use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
        futures::executor::block_on(async {
            let folder = tempfile::tempdir().unwrap();
            let name = folder.path().join("demo.project");
            let mut w = ZipFileWriter::new(Vec::new());
            let media = "C:/test/photo.jpg";
            let entry = |key: String| ZipEntryBuilder::new(key.into(), Compression::Deflate);
            w.write_entry_whole(
                entry("data.json".into()),
                &serde_json::to_vec(&json!({"files":[media],"path":media})).unwrap(),
            )
            .await
            .unwrap();
            w.write_entry_whole(entry(asset_name(media)), b"image")
                .await
                .unwrap();
            std::fs::write(&name, w.close().await.unwrap()).unwrap();
            let data = unpack(File::open(name).unwrap(), folder.path())
                .await
                .unwrap();
            let file = Path::new(string(&data["path"]));
            assert!(file.starts_with(folder.path()));
            assert_eq!(std::fs::read(file).unwrap(), b"image");
        });
    }
}

#[cfg(test)]
mod interchange_tests {
    use super::archive::asset_name;
    use super::*;

    fn service() -> V {
        let mut show = Show::new("Welcome", &[("Verse", "First"), ("Intro", "Second")]);
        let main = show.layout().to_owned();
        let last = show.cues.last().unwrap().id.clone();
        show.data["timestamps"]["modified"] = json!(1234);
        show.data["layouts"]["short"] = json!({"name":"Short","slides":[{"id":last}]});
        json!({
            "project":{"id":"session","name":"Event","created":123,"parent":"/","timeline":{"duration":12},"shows":[
                {"type":"section","id":"header","name":"Gather","color":"#303040"},
                {"type":"show","id":"intro","name":"Opening","layout":"short","scheduleLength":15},
                {"type":"video","id":"demo.mp4","name":"Motion","muted":false,"loop":true},
                {"type":"audio","id":"sound.wav","name":"Sound","notes":"Set level"},
                {"type":"camera","id":"rear","name":"Speaker"},
                {"type":"image","id":"photo.jpeg","name":"Still"},
                {"type":"show","id":"intro","name":"Welcome","layout":main,"providerItemId":"abc"},
                {"type":"DIVIDER","id":"end"}
            ]},
            "shows":{"intro":show.data},"parentFolder":"Team","categories":{"team":{"name":"Team","icon":"book"}},
            "overlays":{"a":{"name":"Banner","items":[]}},"variables":{"test":{"value":42}},
            "tags":{"show":{"topic":{"color":"#abcdef"}}},"actions":{"switch":{"triggers":["change_layout"]}}
        })
    }
    #[test]
    fn layout_repeats_media_and_hidden_entries_survive_native_save() {
        let data = service();
        let p = Project::from_data(data.clone()).unwrap();
        assert_eq!(p.shows.len(), 5);
        assert_eq!(p.hidden_project_entries(), 1);
        assert_eq!(p.shows[0].cues[0].text, "Second");
        assert_eq!(p.shows[4].cues[0].text, "First");
        assert_ne!(p.shows[0].key, p.shows[4].key);
        let video = p.shows[1].cues[0].motion.as_ref().unwrap();
        assert!(video.repeat && !video.muted);
        let audio = crate::actions::Actions::read(&p.shows[2], &p.shows[2].cues[0]);
        assert_eq!(audio.audio.as_deref(), Some(Path::new("sound.wav")));
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("session.fsproject");
        crate::save(&path, &serde_json::to_vec(&p).unwrap()).unwrap();
        let restored = Project::read(&path).unwrap();
        assert_eq!(restored.manifest().unwrap(), data);
    }
    #[test]
    fn independently_edited_references_split_on_export() {
        let mut p = Project::from_data(service()).unwrap();
        let show = Arc::make_mut(&mut p.shows[0]);
        show.data["name"] = json!("Different arrangement");
        show.data["timestamps"]["modified"] = json!(500);
        let output = p.manifest().unwrap();
        assert_eq!(output["shows"].as_object().unwrap().len(), 2);
        let read = Project::from_data(output).unwrap();
        assert_eq!(read.shows[0].name(), "Different arrangement");
        assert_eq!(read.shows[4].name(), "Welcome");
        assert_eq!(read.shows[0].layout(), "short");
    }
    #[test]
    fn packed_roundtrip_uses_utf16_hash_and_resolves_duplicate_basenames() {
        assert_eq!(
            asset_name(r"C:\Shared\Café 🌲.png"),
            "Café 🌲__i1042089922.png"
        );
        let tmp = tempfile::tempdir().unwrap();
        let one = tmp.path().join("a").join("image.jpg");
        let two = tmp.path().join("b").join("image.jpg");
        crate::save(&one, b"\xff\xd8\xffone").unwrap();
        crate::save(&two, b"\xff\xd8\xfftwo").unwrap();
        let mut s = Show::new("Event", &[("One", "A"), ("Two", "B")]);
        s.set_image(&s.cues[0].clone(), Some(&one));
        s.set_image(&s.cues[1].clone(), Some(&two));
        s.data["slides"][&s.cues[0].id]["items"][0]["src"] = json!(two);
        s.compile().unwrap();
        let project = Project {
            shows: vec![Arc::new(s)],
            ..Project::empty()
        };
        let dest = tmp.path().join("full.project");
        assert_eq!(project.write_packed(&dest).unwrap(), 2);
        let restored = Project::read_export(&dest, &tmp.path().join("imports")).unwrap();
        let [a, b] = restored.shows[0].cues.as_slice() else {
            panic!("expected two slides")
        };
        let a = a.image.as_ref().unwrap();
        let b = b.image.as_ref().unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with(tmp.path().join("imports")));
        assert_eq!(std::fs::read(a).unwrap(), std::fs::read(one).unwrap());
        assert_eq!(std::fs::read(b).unwrap(), std::fs::read(two).unwrap());
        assert_eq!(restored.shows[0].cues[0].layers[0].image.as_ref(), Some(b));
    }
    #[test]
    fn malformed_archive_rolls_back_staged_files() {
        use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("damaged.project");
        let imports = tmp.path().join("temp");
        futures::executor::block_on(async {
            let mut zip = ZipFileWriter::new(Vec::new());
            for (key, value) in [
                (
                    "data.json",
                    br#"{"files":["../photo.jpg"],"project":{"shows":[{"id":"missing"}]}}"#
                        as &[u8],
                ),
                ("photo.jpg", b"image"),
                ("../../escape.wav", b"not audio"),
            ] {
                zip.write_entry_whole(ZipEntryBuilder::new(key.into(), Compression::Stored), value)
                    .await
                    .unwrap();
            }
            std::fs::write(&dest, zip.close().await.unwrap()).unwrap();
        });
        assert!(Project::read_export(&dest, &imports).is_err());
        assert!(!tmp.path().join("escape.wav").exists());
        assert_eq!(std::fs::read_dir(imports).unwrap().count(), 0);
    }
    #[test]
    fn packed_export_rejects_untrusted_files_without_overwriting_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("existing.project");
        let fake = tmp.path().join("spoof.jpg");
        std::fs::write(&dest, b"original").unwrap();
        std::fs::write(&fake, b"not an image").unwrap();
        let mut s = Show::new("Event", &[("A", "Intro")]);
        s.set_image(&s.cues[0].clone(), Some(&fake));
        let p = Project {
            shows: vec![Arc::new(s)],
            ..Project::empty()
        };
        assert!(p.write_packed(&dest).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"original");
    }
}
