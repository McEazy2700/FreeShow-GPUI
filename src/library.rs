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
            files: true,
            directories: false,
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
        kind: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut p = self.project().clone();
        let mut changed = false;
        let mut select = self.selection.show;
        let mut errors = vec![];
        for path in paths {
            let result = (|| -> Result<()> {
                match kind {
                    "Media" => {
                        ensure!(
                            matches!(ext(&path).as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif"),
                            "Choose an image"
                        );
                        p.media.push(path);
                    }
                    "Audio" => {
                        ensure!(
                            matches!(ext(&path).as_str(), "mp3" | "wav" | "wma" | "m4a"),
                            "Choose an audio file"
                        );
                        p.audio.push(path);
                    }
                    "Scripture" => {
                        self.bible = bible(&path)?;
                        self.results = (0..self.bible.len().min(200)).collect();
                        return Ok(());
                    }
                    "Project" => {
                        p = Project::read(&path)?;
                        select = 0;
                        self.page = "Show";
                    }
                    _ => {
                        let mut s = Show::load(&path)?;
                        if p.shows.iter().any(|old| old.key == s.key) {
                            s.key = id();
                        }
                        select = p.shows.len();
                        p.shows.push(Arc::new(s));
                        self.page = "Show";
                    }
                }
                changed = true;
                Ok(())
            })();
            if let Err(e) = result {
                errors.push(e.to_string());
            }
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
            self.status = errors.join(" • ");
        }
        cx.notify();
    }
    pub fn export(&self, project: bool, cx: &mut Context<Self>) -> Result<()> {
        let (name, bytes, ext) = if project {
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
