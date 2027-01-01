//! Reusable output styles. Displays keep a copy, so deleting a preset never
//! changes a live output or breaks a saved configuration.
use super::model::{Preset, Style};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub(super) const PRESETS: [(&str, &str, Preset); 6] = [
    ("original", "Original", Preset::Original),
    ("lower", "Lower third", Preset::Captions),
    ("contrast", "High contrast", Preset::Contrast),
    ("key", "Green key", Preset::Key),
    ("portrait", "Portrait", Preset::Vertical),
    ("classic", "Classic", Preset::Classic),
];
const MAX_BYTES: u64 = 4 * 1024 * 1024;
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    id: String,
    pub name: String,
    pub style: Style,
}
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Library(pub Vec<Record>);

pub(super) fn path() -> PathBuf {
    crate::home().join("output-styles.json")
}
impl Library {
    fn validate(&self) -> Result<()> {
        ensure!(self.0.len() <= 128, "Save up to 128 output styles");
        let mut ids = std::collections::HashSet::new();
        let mut names: std::collections::HashSet<_> = PRESETS
            .iter()
            .map(|(_, name, _)| name.to_lowercase())
            .collect();
        for r in &self.0 {
            ensure!(
                r.id.len() == 32
                    && r.id.bytes().all(|b| b.is_ascii_hexdigit())
                    && ids.insert(&r.id),
                "Invalid style ID"
            );
            ensure!(
                !r.name.is_empty()
                    && r.name.trim() == r.name
                    && r.name.chars().count() <= 60
                    && !r.name.chars().any(char::is_control),
                "Enter a style name of 1 to 60 characters"
            );
            ensure!(
                names.insert(r.name.to_lowercase()),
                "Choose a unique style name"
            );
            r.style.validate()?;
        }
        Ok(())
    }
    pub fn read(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        ensure!(file.metadata()?.is_file(), "Invalid output styles file");
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Output styles file exceeds 4 MiB"
        );
        let result: Self = serde_json::from_slice(&bytes)?;
        result.validate()?;
        Ok(result)
    }
    fn commit(&mut self, path: &Path, next: Self) -> Result<()> {
        next.validate()?;
        let data = serde_json::to_vec(&next)?;
        ensure!(
            data.len() as u64 <= MAX_BYTES,
            "Output styles file exceeds 4 MiB"
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|_| anyhow::anyhow!("Another window is editing output styles"))?;
        ensure!(
            &Self::read(path)? == self,
            "Styles changed on disk. Reopen the style editor."
        );
        crate::show::save(path, &data)?;
        *self = next;
        Ok(())
    }
    pub fn save(&mut self, path: &Path, name: &str, style: Style) -> Result<()> {
        let mut next = self.clone();
        next.0.push(Record {
            id: crate::show::id(),
            name: name.trim().to_owned(),
            style,
        });
        self.commit(path, next)
    }
    pub fn remove(&mut self, path: &Path, index: usize) -> Result<()> {
        ensure!(index < self.0.len(), "Style unavailable");
        let mut next = self.clone();
        next.0.remove(index);
        self.commit(path, next)
    }
}
pub(crate) fn api_styles() -> Result<Value> {
    let saved = Library::read(&path())?;
    Ok(Value::Array(
        PRESETS
            .iter()
            .map(|(id, name, _)| json!({"id":id,"name":name,"builtIn":true}))
            .chain(
                saved
                    .0
                    .iter()
                    .map(|r| json!({"id":r.id,"name":r.name,"builtIn":false})),
            )
            .collect(),
    ))
}
pub(crate) fn resolve(id: &str) -> Result<Style> {
    if let Some((_, _, preset)) = PRESETS.iter().find(|(key, _, _)| *key == id) {
        return Ok(preset.style());
    }
    Library::read(&path())?
        .0
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.style)
        .ok_or_else(|| anyhow::anyhow!("Output style unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_windows_and_corruption_cannot_erase_styles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("styles.json");
        let mut l = Library::read(&path).unwrap();
        let mut old = l.clone();
        l.save(&path, "  Main  ", Preset::Key.style()).unwrap();
        assert!(old.save(&path, "Old", Style::default()).is_err());
        assert!(old.0.is_empty());
        let mut copy = Library::read(&path).unwrap();
        assert_eq!(copy.0[0].name, "Main");
        assert_eq!(copy.0[0].style, Preset::Key.style());
        assert_eq!(copy.0[0].id, l.0[0].id);
        copy.remove(&path, 0).unwrap();
        assert!(l.remove(&path, 0).is_err());
        for contents in [b"{broken".as_slice(), &vec![b' '; MAX_BYTES as usize + 1]] {
            std::fs::write(&path, contents).unwrap();
            assert!(copy.save(&path, "Test", Style::default()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), contents);
        }
    }
    #[test]
    fn bad_names_geometry_and_duplicates_leave_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("styles.json");
        let mut l = Library::default();
        l.save(&path, "Stage left", Style::default()).unwrap();
        for bad in [" ", "stage LEFT", "Original", "a\nb", &"b".repeat(61)] {
            assert!(l.save(&path, bad, Style::default()).is_err());
        }
        assert!(
            l.save(
                &path,
                "Invalid",
                Style {
                    scale: 301,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(Library::read(&path).unwrap().0.len(), 1);
    }
}
