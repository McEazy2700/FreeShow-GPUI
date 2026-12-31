use super::*;
use std::path::Path;

#[derive(Default)]
pub struct Player {
    #[cfg(not(windows))]
    child: Option<std::process::Child>,
}
#[cfg(windows)]
fn mci(cmd: &str) -> Result<()> {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn mciSendStringW(
            cmd: *const u16,
            buf: *mut u16,
            n: u32,
            hwnd: *mut std::ffi::c_void,
        ) -> u32;
    }
    let command: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
    // The command buffer is NUL-terminated and lives for this synchronous call.
    let code = unsafe {
        mciSendStringW(
            command.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
        )
    };
    ensure!(code == 0, "Windows media error {code}");
    Ok(())
}
impl Player {
    pub fn stop(&mut self) {
        #[cfg(windows)]
        let _ = mci("close freeshow_audio");
        #[cfg(not(windows))]
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    pub fn play(&mut self, p: &Path) -> Result<()> {
        self.stop();
        ensure!(
            p.is_file() && matches!(ext(p).as_str(), "mp3" | "wav" | "wma" | "m4a"),
            "Select a supported audio file"
        );
        #[cfg(windows)]
        {
            ensure!(!p.to_string_lossy().contains('"'), "Invalid path");
            mci(&format!("open \"{}\" alias freeshow_audio", p.display()))?;
            mci("play freeshow_audio")?;
        }
        #[cfg(not(windows))]
        {
            self.child = Some(
                std::process::Command::new("ffplay")
                    .args(["-nodisp", "-autoexit", "-loglevel", "error", "-i"])
                    .arg(p)
                    .spawn()?,
            );
        }
        Ok(())
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}
fn bible(path: &Path) -> Result<Vec<(String, String)>> {
    let text = std::fs::read_to_string(path)?;
    let xml = roxmltree::Document::parse(&text)?;
    let mut verses = vec![];
    for n in xml
        .descendants()
        .filter(|n| n.has_tag_name("VERS") || n.has_tag_name("v"))
    {
        let Some(ch) = n.parent_element() else {
            continue;
        };
        let Some(book) = ch.parent_element() else {
            continue;
        };
        let name = book
            .attribute("bname")
            .or(book.attribute("n"))
            .unwrap_or("");
        let chapter = ch.attribute("cnumber").or(ch.attribute("n")).unwrap_or("");
        let verse = n.attribute("vnumber").or(n.attribute("n")).unwrap_or("");
        let body = n
            .descendants()
            .filter(|v| v.is_text())
            .filter_map(|v| v.text())
            .collect::<String>();
        verses.push((format!("{name} {chapter}:{verse}"), body));
    }
    ensure!(
        !verses.is_empty(),
        "Choose an OpenSong or Zefania XML Bible"
    );
    Ok(verses)
}
impl Desk {
    pub fn open(&mut self, kind: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: kind != "Folder",
            directories: kind == "Folder",
            multiple: !matches!(kind, "Project" | "Scripture"),
            prompt: Some(format!("Import {kind}").into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(Ok(Some(files))) => this.import(files, kind, w, cx),
                Ok(Err(e)) => {
                    this.status = e.to_string();
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }
    pub fn import(
        &mut self,
        paths: Vec<PathBuf>,
        kind: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = "Importing…".into();
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { load_files(paths, kind) });
        cx.spawn_in(w, async move |this, cx| {
            let files = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if let Err(e) = this.accept(files, w, cx) {
                    this.status = e.to_string();
                }
                this.sync(cx);
            });
        })
        .detach();
    }
    fn accept(
        &mut self,
        files: Vec<Result<Loaded>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.status.clear();
        if self.page == "Edit" && self.editor.changed(self.show(), cx) {
            self.execute(Apply, w, cx)?;
        }
        let mut p = self.project().clone();
        let mut keys = p
            .shows
            .iter()
            .map(|s| s.key.clone())
            .collect::<std::collections::HashSet<_>>();
        let mut changed = false;
        let mut select = self.selection.show;
        let mut errors = vec![];
        for item in files {
            match item {
                Ok(Loaded::Image(path)) => p.media.push(path),
                Ok(Loaded::Audio(path)) => p.audio.push(path),
                Ok(Loaded::Bible(verses)) => {
                    self.bible = verses;
                    self.results = (0..self.bible.len().min(200)).collect();
                    continue;
                }
                Ok(Loaded::Project(project)) => {
                    self.archive_session()?;
                    p = project;
                    select = 0;
                    self.page = "Show";
                }
                Ok(Loaded::Show(mut s)) => {
                    if !keys.insert(s.key.clone()) {
                        s.key = id();
                    }
                    select = p.shows.len();
                    p.shows.push(Arc::new(s));
                    self.page = "Show";
                }
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            }
            changed = true;
        }
        if changed {
            self.checkpoint();
            self.selection = Selection {
                show: select,
                cue: 0,
                project: p,
            };
            self.changed(w, cx);
        }
        if !errors.is_empty() {
            self.status = format!("{} skipped • {}", errors.len(), errors[0]);
        }
        Ok(())
    }
    pub fn archive_session(&self) -> Result<()> {
        self.writer.flush()?;
        let current = home().join("session.json");
        if current.is_file() {
            let folder = home().join("projects");
            std::fs::create_dir_all(&folder)?;
            let dest = folder.join(format!(
                "{}-{}.fsproject",
                chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"),
                &id()[..6]
            ));
            // The writer replaces its file atomically, so an existing snapshot is immutable.
            if std::fs::hard_link(&current, &dest).is_err() {
                std::fs::copy(current, dest)?;
            }
        }
        Ok(())
    }
    pub fn export(&self, project: bool, upstream: bool, cx: &mut Context<Self>) -> Result<()> {
        let (name, bytes, ext) = if upstream {
            (
                &*self.project().name,
                self.project().interchange()?,
                "project",
            )
        } else if project {
            (
                &*self.project().name,
                serde_json::to_vec(self.project())?,
                "fsproject",
            )
        } else {
            (self.show().name(), self.show().export()?, "show")
        };
        let safe = name.replace(['/', '\\', ':', '?', '<', '>', '|', '*', '"'], "_");
        let dir = dirs::document_dir().unwrap_or_else(home);
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{safe}.{ext}")));
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(Ok(Some(mut path))) => {
                        if path.extension().is_none() {
                            path.set_extension(ext);
                        }
                        match save(&path, &bytes) {
                            Ok(()) => format!("Saved {}", path.display()),
                            Err(e) => e.to_string(),
                        }
                    }
                    Ok(Err(e)) => e.to_string(),
                    _ => String::new(),
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}

enum Loaded {
    Show(Show),
    Project(Project),
    Image(PathBuf),
    Audio(PathBuf),
    Bible(Vec<(String, String)>),
}
fn load_files(paths: Vec<PathBuf>, kind: &str) -> Vec<Result<Loaded>> {
    let mut files = vec![];
    let mut results = vec![];
    for path in paths {
        if path.is_dir() {
            match std::fs::read_dir(&path) {
                Ok(dir) => {
                    let mut shows = dir
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|p| ext(p) == "show")
                        .collect::<Vec<_>>();
                    shows.sort();
                    if shows.is_empty() {
                        results.push(Err(anyhow::anyhow!("No .show files in this folder")));
                    }
                    files.extend(shows);
                }
                Err(e) => results.push(Err(e.into())),
            }
        } else {
            files.push(path);
        }
    }
    let only = files.len() == 1;
    for path in files {
        let result = (|| -> Result<Loaded> {
            let suffix = ext(&path);
            if kind == "Project" || (only && matches!(suffix.as_str(), "project" | "fsproject")) {
                return Ok(Loaded::Project(if suffix == "project" {
                    Project::from_export(&path)?
                } else {
                    Project::read(&path)?
                }));
            }
            Ok(match kind {
                "Media" => {
                    ensure!(
                        video::video(&path)
                            || matches!(suffix.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"),
                        "Choose a local image or video"
                    );
                    Loaded::Image(path.clone())
                }
                "Audio" => {
                    ensure!(
                        matches!(suffix.as_str(), "mp3" | "wav" | "wma" | "m4a"),
                        "Choose an audio file"
                    );
                    Loaded::Audio(path.clone())
                }
                "Scripture" => Loaded::Bible(bible(&path)?),
                _ => Loaded::Show(Show::load(&path)?),
            })
        })();
        results.push(result.map_err(|e| {
            anyhow::anyhow!(
                "{} • {}",
                path.file_name().unwrap_or_default().to_string_lossy(),
                e
            )
        }));
    }
    results
}
