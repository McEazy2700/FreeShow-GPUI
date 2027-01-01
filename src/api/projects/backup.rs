//! Stage the exact editable service on the worker. Cancellation deletes
//! the pending file. Only a successful UI-side commit publishes a backup.
use super::{Checked, EXPIRED, Instant, Project, remote};
use std::{
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const FAILED: &str = "Cannot back up the current service. Check local storage";
const MAX_BYTES: usize = 256 * 1024 * 1024;

struct Output<'a> {
    file: &'a mut NamedTempFile,
    left: usize,
    deadline: Instant,
}
impl Write for Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if Instant::now() >= self.deadline || bytes.len() > self.left {
            return Err(io::Error::other("Archive limit exceeded"));
        }
        let count = self.file.write(bytes)?;
        self.left -= count;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
pub(super) struct Backup {
    file: NamedTempFile,
    path: PathBuf,
    deadline: Instant,
}
impl Backup {
    pub(super) fn stage(home: &Path, p: &Project, deadline: Instant) -> Checked<Self> {
        if Instant::now() >= deadline {
            return Err(EXPIRED);
        }
        let folder = home.join("projects");
        remote::backup_folder(&folder).map_err(|_| FAILED)?;
        let mut file = NamedTempFile::new_in(&folder).map_err(|_| FAILED)?;
        {
            let sink = Output {
                file: &mut file,
                deadline,
                left: MAX_BYTES,
            };
            let mut writer = BufWriter::with_capacity(65536, sink);
            serde_json::to_writer(&mut writer, p).map_err(|_| FAILED)?;
            writer.flush().map_err(|_| FAILED)?;
        }
        file.as_file().sync_all().map_err(|_| FAILED)?;
        let path = folder.join(format!(
            "{}-{}.fsproject",
            chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"),
            crate::id()
        ));
        Ok(Self {
            file,
            path,
            deadline,
        })
    }
    pub(super) fn publish(self) -> Checked<()> {
        if Instant::now() >= self.deadline {
            return Err(EXPIRED);
        }
        self.file.persist_noclobber(self.path).map_err(|_| FAILED)?;
        Ok(())
    }
}
