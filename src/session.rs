//! Serialize off the presentation thread. Keep at most one pending snapshot.
//! A single writer guarantees that a stale snapshot cannot win a save race.
use crate::show::{Project, save};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
};
#[derive(Default)]
struct Queue {
    pending: Option<Project>,
    writing: bool,
    shutdown: bool,
    error: Option<String>,
}
type Shared = Arc<(Mutex<Queue>, Condvar)>;
pub struct Writer {
    shared: Shared,
    worker: Option<JoinHandle<()>>,
}
impl Writer {
    pub fn new(path: PathBuf) -> Self {
        let shared = Shared::default();
        let state = shared.clone();
        let worker = std::thread::spawn(move || {
            let (lock, cv) = &*state;
            loop {
                let mut q = cv
                    .wait_while(lock.lock().unwrap(), |q| q.pending.is_none() && !q.shutdown)
                    .unwrap();
                let Some(p) = q.pending.take() else { return };
                q.writing = true;
                drop(q);
                let result = serde_json::to_vec(&p)
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| save(&path, &bytes));
                let mut q = lock.lock().unwrap();
                q.writing = false;
                q.error = result.err().map(|e| format!("Autosave failed • {e}"));
                cv.notify_all();
            }
        });
        Self {
            shared,
            worker: Some(worker),
        }
    }
    pub fn enqueue(&self, p: &Project) {
        self.shared.0.lock().unwrap().pending = Some(p.clone());
        self.shared.1.notify_one();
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
}
