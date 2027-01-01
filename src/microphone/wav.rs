//! A new local, uncompressed PCM file. Keep a playable header checkpoint
//! through long takes. Never silently overwrite or append to another file.
use super::signal::Block;
use anyhow::{Result, ensure};
use std::{
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::{Component, Path},
};

pub(super) fn validate(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)),
        "Choose a local absolute path"
    );
    ensure!(
        path.extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("wav")),
        "Choose a .wav filename"
    );
    #[cfg(windows)]
    {
        use std::path::Prefix;
        ensure!(
            matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)|Prefix::VerbatimDisk(_))),
            "Choose a local drive"
        );
        ensure!(
            path.components()
                .filter_map(|c| if let Component::Normal(s) = c {
                    Some(s)
                } else {
                    None
                })
                .all(|s| !s.to_string_lossy().contains(':')),
            "Alternate streams are not supported"
        );
    }
    ensure!(
        !path.try_exists()?,
        "Choose a new WAV filename. Existing files are never replaced."
    );
    Ok(())
}

#[cfg(windows)]
pub(super) fn local_parent(path: &Path) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, path::Prefix};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Select a folder"))?
        .canonicalize()?;
    let Some(Component::Prefix(prefix)) = dir.components().next() else {
        anyhow::bail!("Select a local folder")
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        anyhow::bail!("Select a local folder")
    };
    let root: Vec<u16> = std::ffi::OsStr::new(&format!("{}:\\", letter as char))
        .encode_wide()
        .chain([0])
        .collect();
    // DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_RAMDISK
    ensure!(
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6),
        "Select a local drive"
    );
    Ok(())
}

fn header(rate: u32, channels: u16, size: u32) -> [u8; 44] {
    let mut out = [0u8; 44];
    out[..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(36 + size).to_le_bytes());
    out[8..16].copy_from_slice(b"WAVEfmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&channels.to_le_bytes());
    out[24..28].copy_from_slice(&rate.to_le_bytes());
    out[28..32].copy_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out[32..34].copy_from_slice(&(channels * 2).to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..].copy_from_slice(&size.to_le_bytes());
    out
}

pub(super) struct Wav {
    file: File,
    rate: u32,
    channels: u16,
    bytes: u32,
    checkpoint: u32,
}
impl Wav {
    pub fn create(path: &Path, rate: u32, channels: u16) -> Result<Self> {
        ensure!(
            (8000..=192000).contains(&rate) && (1..=2).contains(&channels),
            "Unsupported PCM format"
        );
        validate(path)?;
        #[cfg(windows)]
        local_parent(path)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(&header(rate, channels, 0))?;
        Ok(Self {
            file,
            rate,
            channels,
            bytes: 0,
            checkpoint: 0,
        })
    }
    fn refresh(&mut self) -> Result<()> {
        self.file.rewind()?;
        self.file
            .write_all(&header(self.rate, self.channels, self.bytes))?;
        self.file
            .seek(SeekFrom::Start(44 + u64::from(self.bytes)))?;
        self.checkpoint = self.bytes;
        Ok(())
    }
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let size = self
            .bytes
            .checked_add(u32::try_from(data.len())?)
            .filter(|n| *n <= u32::MAX - 36)
            .ok_or_else(|| anyhow::anyhow!("WAV reached its 4 GB limit. Start another file."))?;
        self.file.write_all(data)?;
        self.bytes = size;
        if self.bytes - self.checkpoint >= self.rate * u32::from(self.channels) * 2 {
            self.refresh()?;
        }
        Ok(())
    }
    pub fn pad(&mut self, until: u64) -> Result<()> {
        let align = u64::from(self.channels) * 2;
        let missing = until
            .checked_sub(u64::from(self.bytes) / align)
            .ok_or_else(|| anyhow::anyhow!("Out-of-order microphone data"))?;
        ensure!(
            missing <= u64::from(self.rate) * 2,
            "Over two seconds of microphone audio lost. Check disk speed."
        );
        let mut size = (missing * align) as usize;
        while size > 0 {
            let n = size.min(4096);
            self.write(&[0u8; 4096][..n])?;
            size -= n;
        }
        Ok(())
    }
    pub fn append(&mut self, b: &Block) -> Result<()> {
        self.pad(b.start)?;
        let mut data = [0u8; super::signal::SAMPLES * 2];
        for (sample, pair) in b.pcm[..b.len].iter().zip(data.chunks_exact_mut(2)) {
            pair.copy_from_slice(&sample.to_le_bytes());
        }
        self.write(&data[..b.len * 2])
    }
    pub fn finish(mut self) -> Result<()> {
        let truncate = self.file.set_len(44 + u64::from(self.bytes));
        self.refresh()?;
        truncate?;
        self.file.sync_all()?;
        Ok(())
    }
}
