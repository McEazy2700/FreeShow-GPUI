//! Interchange with the upstream .project export (JSON, or data.json plus media).
use crate::{Arc, PathBuf, Project, Result, Show, V, ensure, ext, home, id, json, save, string};
use anyhow::Context as _;
use std::{collections::HashMap, fs::File, io::Read, path::Path};
const MAX_JSON: u64 = 64 * 1024 * 1024;

fn asset_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let (base, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let hash = path
        .encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32));
    let prefix = if hash < 0 { 'i' } else { 'a' };
    format!("{base}__{prefix}{}.{ext}", hash.unsigned_abs())
}
async fn unpack(file: File, folder: &Path) -> Result<V> {
    use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
    let mut zip =
        async_zip::base::read::seek::ZipFileReader::new(BufReader::new(AllowStdIo::new(file)))
            .await?;
    let names = zip
        .file()
        .entries()
        .iter()
        .enumerate()
        .filter_map(|(n, e)| Some((e.filename().as_str().ok()?.to_string(), (n, e.crc32()))))
        .collect::<HashMap<_, _>>();
    let &(index, checksum) = names
        .get("data.json")
        .context("No project data in archive")?;
    let mut bytes = vec![];
    {
        let mut reader = zip.reader_without_entry(index).await?;
        (&mut reader)
            .take(MAX_JSON + 1)
            .read_to_end(&mut bytes)
            .await?;
        ensure!(
            bytes.len() as u64 <= MAX_JSON && reader.compute_hash() == checksum,
            "Invalid project data"
        );
    }
    let mut data: V = serde_json::from_slice(&bytes)?;
    let mut media = HashMap::new();
    let mut budget = 1024u64 * 1024 * 1024;
    for path in data["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
    {
        let Some(&(n, crc)) = names.get(&asset_name(path)) else {
            continue;
        };
        let suffix = ext(Path::new(path));
        if !matches!(
            suffix.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "mp3"
                | "wav"
                | "m4a"
                | "mp4"
                | "webm"
                | "mov"
                | "mkv"
        ) {
            continue;
        }
        let mut reader = zip.reader_without_entry(n).await?;
        let mut buf = vec![];
        let cap = budget.min(128 * 1024 * 1024);
        (&mut reader).take(cap + 1).read_to_end(&mut buf).await?;
        ensure!(
            buf.len() as u64 <= cap && reader.compute_hash() == crc,
            "Media too large or damaged"
        );
        budget -= buf.len() as u64;
        // Archive names must never decide where a file is written.
        let dest = folder.join(format!("{}.{suffix}", id()));
        save(&dest, &buf)?;
        media.insert(path.to_owned(), dest);
    }
    fn relink(v: &mut V, media: &HashMap<String, PathBuf>) {
        match v {
            V::Array(arr) => {
                for item in arr {
                    relink(item, media);
                }
            }
            V::Object(map) => {
                for (k, v) in map.iter_mut() {
                    if matches!(k.as_str(), "path" | "id" | "src")
                        && let Some(p) = media.get(string(v))
                    {
                        *v = json!(p);
                    } else {
                        relink(v, media);
                    }
                }
            }
            _ => {}
        }
    }
    relink(&mut data, &media);
    Ok(data)
}
impl Project {
    pub fn from_export(path: &Path) -> Result<Self> {
        let mut f = File::open(path)?;
        let mut magic = [0; 2];
        f.read_exact(&mut magic)?;
        use std::io::Seek;
        f.rewind()?;
        let data = if magic == *b"PK" {
            futures::executor::block_on(unpack(f, &home().join("imports").join(id())))?
        } else {
            ensure!(f.metadata()?.len() <= MAX_JSON, "Project exceeds 64 MiB");
            serde_json::from_reader(std::io::BufReader::new(f))?
        };
        Self::from_data(&data)
    }
    fn from_data(data: &V) -> Result<Self> {
        let info = &data["project"];
        let refs = info["shows"]
            .as_array()
            .context("No show order in project")?;
        let mut p = Project {
            name: string(&info["name"]).into(),
            shows: vec![],
            media: vec![],
            audio: vec![],
            date: chrono::Local::now().format("%Y-%m-%d").to_string(),
            agenda: string(&info["notes"]).into(),
            overlays: vec![],
            cols: 4,
        };
        let mut seen = std::collections::HashSet::new();
        for entry in refs {
            let key = entry["id"].as_str().context("Invalid project reference")?;
            match string(&entry["type"]) {
                "show" | "" => {
                    let mut doc = data["shows"][key].clone();
                    ensure!(
                        doc.is_object() && doc["settings"].is_object(),
                        "Show {key} is missing"
                    );
                    if let Some(layout) = entry["layout"].as_str()
                        && doc["layouts"][layout].is_object()
                    {
                        doc["settings"]["activeLayout"] = json!(layout);
                    }
                    let mut s = Show {
                        key: if seen.insert(key) { key.into() } else { id() },
                        data: doc,
                        cues: vec![],
                        groups: vec![],
                    };
                    s.compile()?;
                    p.shows.push(Arc::new(s));
                }
                "image" | "video" | "audio" if !crate::show::local_file(Path::new(key)) => continue,
                "image" => {
                    ensure!(
                        matches!(
                            ext(Path::new(key)).as_str(),
                            "jpg" | "jpeg" | "png" | "webp" | "gif"
                        ),
                        "Invalid image path"
                    );
                    p.media.push(key.into());
                    p.shows.push(Arc::new(Show::load(Path::new(key))?));
                }
                "video" => p.media.push(key.into()),
                "audio" => p.audio.push(key.into()),
                _ => {}
            }
        }
        ensure!(!p.shows.is_empty(), "No supported shows");
        Ok(p)
    }
    pub fn interchange(&self) -> Result<Vec<u8>> {
        let refs = self
            .shows
            .iter()
            .map(|s| json!({"id":s.key,"name":s.name(),"type":"show","layout":s.layout()}))
            .collect::<Vec<_>>();
        let shows = self
            .shows
            .iter()
            .map(|s| (&s.key, &s.data))
            .collect::<HashMap<_, _>>();
        let mut obj = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"name":self.name,"parent":"/","notes":self.agenda,"shows":refs},"parentFolder":""});
        obj["shows"] = serde_json::to_value(shows)?;
        Ok(serde_json::to_vec(&obj)?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_preserves_order_and_links() {
        let p = Project::example();
        let doc = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
        let imported = Project::from_data(&doc).unwrap();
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
