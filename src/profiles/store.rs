//! The registry holds labels and local identifiers only. A label is never
//! joined to a filesystem path. The original app data directory is Default.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, Metadata, OpenOptions},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

pub(super) const DEFAULT: &str = "Default";
pub(super) const MAX_PROFILES: usize = 64;
const MAX_BYTES: u64 = 64 * 1024;
const REGISTRY: &str = "profiles.json";
const DIRECTORIES: &str = "profiles";
const LOCK: &str = "profiles.lock";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registry {
    version: u8,
    // Empty means Default. Keep this field mandatory so a truncated or
    // unrecognized file cannot silently reset the selection.
    pub(super) next: String,
    pub(super) profiles: Vec<Entry>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: 1,
            next: String::new(),
            profiles: vec![],
        }
    }
}

fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && !matches!(name, "." | "..") && name == name.trim(),
        "Enter a profile name"
    );
    ensure!(
        name.chars().take(49).count() <= 48,
        "Use at most 48 characters for a profile name"
    );
    ensure!(!name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{feff}')), "Use a name without path separators or control characters");
    ensure!(
        !name.eq_ignore_ascii_case(DEFAULT),
        "Default is reserved for the original profile"
    );
    Ok(())
}

fn check_id(id: &str) -> Result<()> {
    let bytes = id.as_bytes();
    ensure!(
        bytes.len() == 32
            && bytes.iter().all(|b| matches!(*b,b'0'..=b'9'|b'a'..=b'f'))
            && bytes[12] == b'4'
            && matches!(bytes[16], b'8' | b'9' | b'a' | b'b'),
        "Invalid local profile ID"
    );
    Ok(())
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reparse points include directory junctions as well as symlinks.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(super) fn directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).context("Profile folder unavailable")?;
    ensure!(
        meta.is_dir() && !linked(&meta),
        "Profile folder must be a local directory, not a link"
    );
    Ok(())
}

// Reject special files before opening. Also use no-follow flags and recheck
// the open handle so a link cannot be substituted between stat and open.
pub(super) fn open_file(path: &Path, for_lock: bool) -> Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => ensure!(
            meta.is_file() && !linked(&meta),
            "Unsafe profile settings file"
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !for_lock {
                return Ok(None);
            }
        }
        Err(e) => return Err(e.into()),
    }
    let mut opts = OpenOptions::new();
    opts.read(true)
        .write(for_lock)
        .truncate(false)
        .create(for_lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !linked(&meta),
        "Unsafe profile settings file"
    );
    Ok(Some(file))
}

impl Entry {
    pub(super) fn directory(&self, base: &Path) -> Result<PathBuf> {
        check_id(&self.id)?;
        let parent = base.join(DIRECTORIES);
        directory(&parent)?;
        let path = parent.join(&self.id);
        directory(&path)?;
        Ok(path)
    }
}

impl Registry {
    fn validate(&self) -> Result<()> {
        ensure!(self.version == 1, "Unsupported profile registry version");
        ensure!(self.profiles.len() <= MAX_PROFILES, "Too many profiles");
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for entry in &self.profiles {
            check_id(&entry.id)?;
            check_name(&entry.name)?;
            ensure!(ids.insert(entry.id.as_str()), "Duplicate profile ID");
            ensure!(
                names.insert(entry.name.to_lowercase()),
                "A profile with this name already exists"
            );
        }
        ensure!(
            self.next.is_empty() || ids.contains(self.next.as_str()),
            "Unknown launch profile"
        );
        Ok(())
    }

    pub(super) fn read(base: &Path) -> Result<Self> {
        let Some(file) = open_file(&base.join(REGISTRY), false)? else {
            return Ok(Self::default());
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Profile registry is too large"
        );
        let registry: Self =
            serde_json::from_slice(&bytes).context("Unreadable profile registry")?;
        registry.validate()?;
        Ok(registry)
    }
    pub(super) fn selected(&self) -> Option<&Entry> {
        self.profiles.iter().find(|entry| entry.id == self.next)
    }
    pub(super) fn selected_name(&self) -> &str {
        self.selected().map_or(DEFAULT, |entry| entry.name.as_str())
    }

    fn update(
        &mut self,
        base: &Path,
        edit: impl FnOnce(&mut Registry) -> Result<()>,
    ) -> Result<()> {
        // An independent lock survives atomic replacement of the registry.
        // Compare against the view the operator saw before accepting a click.
        fs::create_dir_all(base)?;
        let guard = open_file(&base.join(LOCK), true)?.context("Cannot open profile lock")?;
        guard
            .try_lock()
            .context("Profiles are in use. Reload and try again")?;
        ensure!(
            Self::read(base)? == *self,
            "Profiles changed in another window. Reload before saving"
        );
        let mut changed = self.clone();
        edit(&mut changed)?;
        changed.validate()?;
        let bytes = serde_json::to_vec_pretty(&changed)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Profile registry is too large"
        );
        crate::show::save(&base.join(REGISTRY), &bytes)
            .context("Could not save profile settings")?;
        *self = changed;
        Ok(())
    }
    pub(super) fn create(&mut self, base: &Path, label: &str) -> Result<()> {
        let label = label.trim();
        check_name(label)?;
        self.update(base, |state| {
            ensure!(
                state.profiles.len() < MAX_PROFILES,
                "At most {MAX_PROFILES} additional profiles are supported"
            );
            let entry = Entry {
                id: uuid::Uuid::new_v4().simple().to_string(),
                name: label.to_owned(),
            };
            state.profiles.push(entry.clone());
            state.validate()?;
            let parent = base.join(DIRECTORIES);
            match fs::create_dir(&parent) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
            directory(&parent)?;
            // Never reuse an existing directory, including any unregistered copy.
            fs::create_dir(parent.join(&entry.id))
                .context("Could not create a new profile folder")?;
            entry.directory(base)?;
            Ok(())
        })
    }
    pub(super) fn select(&mut self, base: &Path, id: &str) -> Result<()> {
        self.update(base, |state| {
            if !id.is_empty() {
                state
                    .profiles
                    .iter()
                    .find(|entry| entry.id == id)
                    .context("Unknown profile. Reload and try again")?
                    .directory(base)?;
            }
            state.next = id.into();
            Ok(())
        })
    }
}

pub(super) struct Launch {
    pub(super) base: PathBuf,
    pub(super) home: PathBuf,
    pub(super) active: Option<Entry>,
    pub(super) warning: Option<String>,
}

impl Launch {
    pub(super) fn resolve(base: PathBuf) -> Self {
        let selected = (|| -> Result<_> {
            let registry = Registry::read(&base)?;
            let active = registry.selected().cloned();
            let home = match &active {
                Some(entry) => entry.directory(&base)?,
                None => base.clone(),
            };
            Ok((active, home))
        })();
        match selected {
            Ok((active, home)) => Self {
                base,
                home,
                active,
                warning: None,
            },
            Err(e) => Self {
                home: base.clone(),
                base,
                active: None,
                warning: Some(format!("Opened Default. {e}. Check Settings → Profiles.")),
            },
        }
    }
    pub(super) fn name(&self) -> &str {
        self.active
            .as_ref()
            .map_or(DEFAULT, |entry| entry.name.as_str())
    }
    pub(super) fn id(&self) -> &str {
        self.active.as_ref().map_or("", |entry| entry.id.as_str())
    }
}
