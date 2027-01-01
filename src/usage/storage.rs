//! One writer per profile. A disk stall may replace an older pending
//! snapshot but never a later one. No file I/O runs from the paint callback.
use super::model::History;
use anyhow::{Context as _, Result, ensure};
use std::{
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::Path,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
};
use tempfile::NamedTempFile;

pub(super) fn local(path: &Path) -> Result<()> {
    let s = path.to_string_lossy();
    ensure!(
        crate::show::local_file(path) && !s.contains("://") && !s.chars().any(char::is_control),
        "Use a local file"
    );
    // Inspect parents first so querying the leaf cannot traverse a saved
    // junction or linked folder before we've checked that folder.
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if let Ok(m) = p.symlink_metadata() {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    m.file_attributes() & 0x400 == 0,
                    "Avoid junctions and linked files"
                );
            }
            ensure!(!m.is_symlink(), "Avoid linked files");
        }
    }
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<Vec<u8>> {
    local(path)?;
    ensure!(path.metadata()?.is_file(), "Choose a regular JSON file");
    let mut buf = vec![];
    const CAP: u64 = 32 * 1024 * 1024;
    File::open(path)?.take(CAP + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= CAP, "Usage log exceeds 32 MiB");
    // A byte cap alone permits millions of tiny JSON elements. Limit
    // structural tokens before deserializing, ignoring quoted punctuation.
    let (mut quoted, mut escaped, mut tokens) = (false, false, 0usize);
    for &b in &buf {
        if escaped {
            escaped = false;
        } else if b == b'\\' && quoted {
            escaped = true;
        } else if b == b'"' {
            quoted = !quoted;
        } else if !quoted && matches!(b, b'[' | b'{' | b',') {
            tokens += 1;
            ensure!(tokens <= 100_000, "Too many usage fields");
        }
    }
    Ok(buf)
}

fn write(folder: &Path, data: &History) -> Result<()> {
    local(folder)?;
    data.check()?;
    let mut tmp = NamedTempFile::new_in(folder)?;
    {
        let mut w = BufWriter::with_capacity(65536, &mut tmp);
        serde_json::to_writer(&mut w, data)?;
        w.flush()?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist(folder.join("history.json"))?;
    Ok(())
}

#[derive(Default)]
struct Queue {
    pending: Option<Arc<History>>,
    writing: bool,
    stop: bool,
    error: bool,
}
pub(super) struct Writer {
    state: Arc<(Mutex<Queue>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}
impl Writer {
    pub fn open(home: &Path) -> Result<(Arc<History>, Self)> {
        let folder = home.join("usage");
        local(&folder)?;
        fs::create_dir_all(&folder)?;
        let path = folder.join("history.json");
        local(&path)?;
        let guard = folder.join(".lock");
        local(&guard)?;
        if let Ok(m) = guard.symlink_metadata() {
            ensure!(m.is_file(), "Invalid usage lock")
        }
        let lock = File::options()
            .write(true)
            .read(true)
            .truncate(false)
            .create(true)
            .open(&guard)?;
        lock.try_lock()
            .context("Usage log open in another window")?;
        let log = if path.try_exists()? {
            let bytes = read(&path)?;
            let log: History = serde_json::from_slice(&bytes)
                .context("Cannot open usage history. Original retained")?;
            log.check()?;
            log
        } else {
            History::default()
        };
        let state = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let other = state.clone();
        let worker = std::thread::Builder::new()
            .name("usage-history".into())
            .spawn(move || {
                let _guard = lock;
                let (queue, cv) = &*other;
                loop {
                    let mut q = cv
                        .wait_while(queue.lock().unwrap(), |q| q.pending.is_none() && !q.stop)
                        .unwrap();
                    let Some(snapshot) = q.pending.take() else {
                        return;
                    };
                    q.writing = true;
                    drop(q);
                    let failed = write(&folder, &snapshot).is_err();
                    let mut q = queue.lock().unwrap();
                    q.error = failed;
                    q.writing = false;
                    cv.notify_all();
                }
            })?;
        Ok((
            Arc::new(log),
            Self {
                state,
                worker: Some(worker),
            },
        ))
    }
    pub fn send(&self, data: Arc<History>) {
        self.state.0.lock().unwrap().pending = Some(data);
        self.state.1.notify_all();
    }
    pub fn failed(&self) -> bool {
        self.state.0.lock().unwrap().error
    }
    pub fn flush(&self) -> Result<()> {
        let (queue, cv) = &*self.state;
        let q = cv
            .wait_while(queue.lock().unwrap(), |q| q.pending.is_some() || q.writing)
            .unwrap();
        ensure!(
            !q.error,
            "Song usage was not saved. Check local storage in Settings → Song usage"
        );
        Ok(())
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.state.0.lock().unwrap().stop = true;
        self.state.1.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
