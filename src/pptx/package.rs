//! Read an OOXML package without mapping any member or relationship to a
//! filesystem path. Only bounded XML and raster image payloads are retained.
use super::*;
use async_zip::base::read::seek::ZipFileReader;
use futures::io::{AllowStdIo, AsyncReadExt, BufReader};
use std::{cell::Cell, collections::HashSet, fs::File};
const MIB: usize = 1 << 20;
pub(super) struct Package {
    pub parts: HashMap<String, Vec<u8>>,
    work: Cell<usize>,
}
pub(super) struct Part<'a> {
    pub doc: roxmltree::Document<'a>,
    pub links: Links,
}
#[derive(Default)]
pub(super) struct Links(HashMap<String, (String, String)>);
impl Links {
    pub fn get(&self, id: &str, kind: &str) -> Option<&str> {
        let (k, path) = self.0.get(id)?;
        (k == kind).then_some(path)
    }
    pub fn path(&self, kind: &str) -> Option<&str> {
        self.0
            .values()
            .find(|(k, _)| k == kind)
            .map(|(_, p)| p.as_str())
    }
}

fn resolve(owner: &str, target: &str) -> Result<String> {
    ensure!(
        target.len() <= 2048
            && !target.contains(['\\', ':', '\0', '#', '?'])
            && !target.starts_with("//"),
        "Invalid PowerPoint relationship"
    );
    let mut parts = vec![];
    if !target.starts_with('/')
        && let Some((dir, _)) = owner.rsplit_once('/')
    {
        parts.extend(dir.split('/'));
    }
    for part in target.trim_start_matches('/').split('/') {
        match part {
            "." => {}
            ".." => {
                parts
                    .pop()
                    .context("PowerPoint relationship leaves package")?;
            }
            "" => anyhow::bail!("Empty PowerPoint path segment"),
            _ => parts.push(part),
        }
    }
    ensure!(!parts.is_empty(), "Empty PowerPoint relationship");
    Ok(parts.join("/").replace("%20", " "))
}
impl Package {
    pub async fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let info = file.metadata()?;
        ensure!(
            info.is_file() && info.len() <= 256 * MIB as u64,
            "PowerPoint files must be regular files under 256 MiB"
        );
        let mut zip = ZipFileReader::new(BufReader::new(AllowStdIo::new(file))).await?;
        let mut parts = HashMap::new();
        let mut seen = HashSet::new();
        ensure!(
            zip.file().entries().len() <= 8192,
            "Too many PowerPoint package members"
        );
        let mut left = 192 * MIB;
        for i in 0..zip.file().entries().len() {
            let e = &zip.file().entries()[i];
            let name = e.filename().as_str()?.to_owned();
            ensure!(
                name.len() <= 2048
                    && !name.contains(['\\', ':', '\0'])
                    && !name.starts_with('/')
                    && !name.split('/').any(|s| s == ".." || s == "."),
                "Unsafe PowerPoint member name"
            );
            ensure!(seen.insert(name.clone()), "Duplicate PowerPoint member");
            if !name.starts_with("ppt/") || name.ends_with('/') {
                continue;
            }
            let limit = if name.ends_with(".xml") || name.ends_with(".rels") {
                4 * MIB
            } else if name.starts_with("ppt/media/") && is_raster(&name) {
                32 * MIB
            } else {
                continue;
            };
            let size = e.uncompressed_size();
            ensure!(size <= limit.min(left) as u64, "Oversized PowerPoint part");
            let checksum = e.crc32();
            let mut reader = zip.reader_without_entry(i).await?;
            let mut data = Vec::new();
            (&mut reader).take(size + 1).read_to_end(&mut data).await?;
            ensure!(
                data.len() as u64 == size && reader.compute_hash() == checksum,
                "Damaged PowerPoint part"
            );
            left -= data.len();
            parts.insert(name, data);
        }
        Ok(Self {
            parts,
            work: Cell::new(160 * MIB),
        })
    }
    pub fn xml(&self, path: &str) -> Result<roxmltree::Document<'_>> {
        let data = self
            .parts
            .get(path)
            .with_context(|| format!("Missing PowerPoint part {path}"))?;
        self.work.set(
            self.work
                .get()
                .checked_sub(data.len())
                .context("Too many repeated PowerPoint parts")?,
        );
        let text = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
        Ok(roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                nodes_limit: 120000,
                ..Default::default()
            },
        )?)
    }
    pub fn part(&self, path: &str) -> Result<Part<'_>> {
        let doc = self.xml(path)?;
        let mut links = Links::default();
        let (dir, name) = path
            .rsplit_once('/')
            .context("Invalid PowerPoint part path")?;
        let rels = format!("{dir}/_rels/{name}.rels");
        if self.parts.contains_key(&rels) {
            let data = self.xml(&rels)?;
            for link in data
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("Relationship"))
            {
                let kind = link
                    .attribute("Type")
                    .unwrap_or("")
                    .rsplit('/')
                    .next()
                    .unwrap_or("");
                if link.attribute("TargetMode") == Some("External")
                    || !matches!(
                        kind,
                        "slide"
                            | "slideLayout"
                            | "slideMaster"
                            | "theme"
                            | "notesSlide"
                            | "image"
                            | "chart"
                    )
                {
                    continue;
                }
                let id = link.attribute("Id").context("Missing relationship ID")?;
                let target = resolve(
                    path,
                    link.attribute("Target")
                        .context("Missing relationship target")?,
                )?;
                ensure!(
                    links
                        .0
                        .insert(id.to_string(), (kind.to_string(), target))
                        .is_none(),
                    "Duplicate PowerPoint relationship ID"
                );
            }
        }
        Ok(Part { doc, links })
    }
}

fn is_raster(name: &str) -> bool {
    matches!(
        crate::show::ext(Path::new(name)).as_str(),
        "png" | "jpeg" | "jpg" | "gif" | "bmp" | "webp"
    )
}
