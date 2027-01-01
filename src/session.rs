//! Serialize off the presentation thread. Keep at most one pending snapshot.
//! A single writer guarantees that a stale snapshot cannot win a save race.
mod resume;
use crate::show::{Project, save_json};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
};
#[derive(Default)]
struct Queue {
    revision: u64,
    pending: Option<Project>,
    writing: bool,
    shutdown: bool,
    error: Option<String>,
}
type Shared = Arc<(Mutex<Queue>, Condvar)>;
pub struct Writer {
    path: PathBuf,
    pub fresh: bool,
    guard: Option<std::fs::File>,
    shared: Shared,
    worker: Option<JoinHandle<()>>,
}
impl Writer {
    /// A lock on a separate file survives atomic replacement of session.json.
    /// Secondary operators never overwrite the first operator's project.
    pub fn open(dir: &std::path::Path) -> (Project, Self, String) {
        let primary = dir.join("session.json");
        let archive = dir.join("projects");
        let lock = (|| -> std::io::Result<std::fs::File> {
            std::fs::create_dir_all(dir)?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join("session.lock"))?;
            file.try_lock().map_err(std::io::Error::from)?;
            Ok(file)
        })();
        let mut status = String::new();
        let mut path = primary.clone();
        let guard = match lock {
            Ok(file) => Some(file),
            Err(e) => {
                status = format!(
                    "Session in use or unavailable ({e}). Saving separately in Previous projects."
                );
                path = archive.join(format!("Parallel-{}.fsproject", crate::show::id()));
                None
            }
        };
        let exists = primary.try_exists();
        let fresh = matches!(exists, Ok(false)) && guard.is_some();
        let project = match exists {
            Ok(false) => Project::example(),
            _ => match Project::read(&primary) {
                Ok(project) => project,
                Err(error) => {
                    // Preserve the damaged file even if this directory is out
                    // of space or a network share is temporarily unavailable.
                    let recovered = Project::read(&archive.join("Autosave.fsproject"));
                    status = format!(
                        "Session unavailable ({error}). {} Saving separately in Previous projects.",
                        if recovered.is_ok() {
                            "Loaded previous autosave."
                        } else {
                            "Opened sample service."
                        }
                    );
                    path = archive.join(format!("Recovery-{}.fsproject", crate::show::id()));
                    recovered.unwrap_or_else(|_| Project::example())
                }
            },
        };
        let mut writer = Self::new(path);
        writer.guard = guard;
        writer.fresh = fresh;
        (project, writer, status)
    }
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn new(path: PathBuf) -> Self {
        let shared = Shared::default();
        let state = shared.clone();
        let target = path.clone();
        let worker = std::thread::spawn(move || {
            let path = target;
            let mut snapshot = None::<std::time::Instant>;
            let (lock, cv) = &*state;
            loop {
                let mut q = cv
                    .wait_while(lock.lock().unwrap(), |q| q.pending.is_none() && !q.shutdown)
                    .unwrap();
                let Some(p) = q.pending.take() else { return };
                q.writing = true;
                drop(q);
                // Keep one previous, independently readable project. Capture
                // the pre-edit version at most every ten minutes. Never block
                // saving the latest work when the extra backup is unavailable.
                if path.file_name().is_some_and(|name| name == "session.json")
                    && snapshot.is_none_or(|t| t.elapsed().as_secs() >= 600)
                    && path.is_file()
                {
                    if let Err(e) = backup(&path) {
                        eprintln!("Could not retain previous autosave: {e}");
                    }
                    snapshot = Some(std::time::Instant::now());
                }
                let result = save_json(&path, &p);
                let mut q = lock.lock().unwrap();
                q.writing = false;
                q.error = result.err().map(|e| format!("Autosave failed • {e}"));
                cv.notify_all();
            }
        });
        Self {
            path,
            guard: None,
            fresh: false,
            shared,
            worker: Some(worker),
        }
    }
    pub fn enqueue(&self, p: &Project) {
        let mut queue = self.shared.0.lock().unwrap();
        queue.revision = queue.revision.wrapping_add(1);
        queue.pending = Some(p.clone());
        drop(queue);
        self.shared.1.notify_one();
    }
    /// The revision increments when an edit is queued, even before it reaches disk.
    pub(crate) fn revision(&self) -> u64 {
        self.shared.0.lock().unwrap().revision
    }
    pub fn error(&self) -> Option<String> {
        self.shared.0.lock().unwrap().error.clone()
    }
    pub fn flush(&self) -> anyhow::Result<()> {
        let (lock, cv) = &*self.shared;
        let q = cv
            .wait_while(lock.lock().unwrap(), |q| q.pending.is_some() || q.writing)
            .unwrap();
        if let Some(e) = &q.error {
            anyhow::bail!("{e}")
        }
        Ok(())
    }
}
fn backup(path: &std::path::Path) -> anyhow::Result<()> {
    let dir = path.with_file_name("projects");
    std::fs::create_dir_all(&dir)?;
    let staging = tempfile::tempdir_in(&dir)?;
    let pending = staging.path().join("previous");
    if std::fs::hard_link(path, &pending).is_err() {
        std::fs::copy(path, &pending)?;
    }
    std::fs::rename(pending, dir.join("Autosave.fsproject"))?;
    Ok(())
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().shutdown = true;
        self.shared.1.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newest_snapshot_wins_and_shutdown_drains() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("service.json");
        let mut p = Project::example();
        let writer = Writer::new(path.clone());
        for n in 0..100 {
            p.name = n.to_string();
            writer.enqueue(&p);
        }
        writer.flush().unwrap();
        assert_eq!(Project::read(&path).unwrap().name, "99");
        p.name = "final".into();
        writer.enqueue(&p);
        drop(writer);
        assert_eq!(Project::read(&path).unwrap().name, "final");
    }
    #[test]
    fn propagates_failures() {
        let dir = tempfile::tempdir().unwrap();
        let writer = Writer::new(dir.path().into());
        writer.enqueue(&Project::example());
        assert!(writer.flush().is_err());
    }
    #[test]
    fn overlapping_sessions_cannot_overwrite_each_other() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut first, a, s) = Writer::open(tmp.path());
        assert!(s.is_empty());
        first.name = "primary".into();
        a.enqueue(&first);
        a.flush().unwrap();
        let (mut second, b, warning) = Writer::open(tmp.path());
        assert!(!warning.is_empty());
        assert_eq!(second.name, "primary");
        assert_ne!(a.path(), b.path());
        second.name = "alternate".into();
        b.enqueue(&second);
        b.flush().unwrap();
        assert_eq!(Project::read(a.path()).unwrap().name, "primary");
        assert_eq!(Project::read(b.path()).unwrap().name, "alternate");
        let path = a.path().to_owned();
        drop(a);
        let (_, c, s) = Writer::open(tmp.path());
        assert!(s.is_empty());
        assert_eq!(c.path(), path);
    }

    #[test]
    fn malformed_primary_is_preserved_and_previous_project_reopens() {
        let tmp = tempfile::tempdir().unwrap();
        let primary = tmp.path().join("session.json");
        let mut p = Project::example();
        p.name = "First project".into();
        save_json(&primary, &p).unwrap();
        let (_, a, _) = Writer::open(tmp.path());
        p.name = "Second project".into();
        a.enqueue(&p);
        a.flush().unwrap();
        drop(a);
        std::fs::write(&primary, b"broken").unwrap();
        let (recovered, b, s) = Writer::open(tmp.path());
        assert!(s.contains("Loaded previous autosave"));
        assert_eq!(recovered.name, "First project");
        b.enqueue(&recovered);
        b.flush().unwrap();
        assert_eq!(std::fs::read(primary).unwrap(), b"broken");
        assert_ne!(b.path(), tmp.path().join("projects/Autosave.fsproject"));
    }
}
